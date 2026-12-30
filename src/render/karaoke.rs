//! 动画与逐字擦亮的纯计算部分：缓动、淡入淡出、扫描头平滑、水平滚动位移。
//! 渲染器只持有状态并调用这里，时间由调用方按帧推进（预览走确定性的固定步长）。

use super::layout::{
    HORIZONTAL_SCROLL_ANCHOR_RATIO, SCAN_CONVERGE_EPSILON, SCAN_SMOOTHING_BACKWARD_TOLERANCE,
    SCAN_SMOOTHING_MAX_JUMP, SECONDARY_OPACITY_FLOOR, SECONDARY_OPACITY_SWING,
    SECONDARY_OPACITY_SMOOTHING, WORD_SCAN_SMOOTHING_MS,
};

pub fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    /// WPF 的 `DoubleAnimation` 默认线性：悬停白膜与模糊半径的淡入淡出走这条。
    Linear,
    /// 上滚用的减速曲线，接近 CSS 的 `cubic-bezier(0.22, 0.72, 0.24, 1)`。
    #[allow(dead_code)]
    OutCubic,
}

impl Ease {
    fn apply(self, t: f64) -> f64 {
        match self {
            Ease::Linear => t.clamp(0.0, 1.0),
            Ease::OutCubic => ease_out_cubic(t),
        }
    }
}

/// 一个正在（或已经）从 `from` 走到 `to` 的数值。
#[derive(Clone, Copy, Debug)]
pub struct Anim {
    from: f64,
    to: f64,
    elapsed: f64,
    duration: f64,
    ease: Ease,
}

impl Anim {
    pub fn settled(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            elapsed: 0.0,
            duration: 1.0,
            ease: Ease::Linear,
        }
    }

    pub fn value(&self) -> f64 {
        if (self.to - self.from).abs() < 1e-9 {
            return self.to;
        }

        let progress = (self.elapsed / self.duration.max(1.0)).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * self.ease.apply(progress)
    }

    /// 改目标值：从"当前值"接着走，中途改方向不会跳回最初的起点。
    pub fn retarget(&mut self, to: f64, duration_ms: f64, ease: Ease) {
        let current = self.value();
        self.from = current;
        self.to = to;
        self.elapsed = 0.0;
        self.duration = duration_ms.max(1.0);
        self.ease = ease;
    }

    /// 推进 `dt_ms`；返回 `true` 表示还在动。
    pub fn step(&mut self, dt_ms: f64) -> bool {
        if (self.to - self.from).abs() < 1e-9 {
            return false;
        }

        self.elapsed += dt_ms;
        self.elapsed < self.duration
    }

    pub fn is_running(&self) -> bool {
        (self.to - self.from).abs() >= 1e-9 && self.elapsed < self.duration
    }
}

/// 扫描头的平滑状态：权威进度与显示进度。
#[derive(Clone, Copy, Debug, Default)]
pub struct Scan {
    target: Option<f64>,
    display: f64,
}

impl Scan {
    pub fn target(&self) -> Option<f64> {
        self.target
    }

    pub fn display(&self) -> f64 {
        self.display
    }

    pub fn clear(&mut self) {
        self.target = None;
        self.display = 0.0;
    }

    /// 下发新的权威进度。只有"向前小步推进"才保留平滑；倒退或大跳直接落位。
    pub fn set_target(&mut self, progress: Option<f64>) {
        let value = match progress {
            Some(value) => value.clamp(0.0, 1.0),
            None => {
                self.clear();
                return;
            }
        };

        let previous = self.display;
        if self.target.is_none()
            || value < previous - SCAN_SMOOTHING_BACKWARD_TOLERANCE
            || value - previous > SCAN_SMOOTHING_MAX_JUMP
        {
            self.display = value;
        }

        self.target = Some(value);
    }

    /// 推进一步平滑；返回 `true` 表示还没收敛、仍需重绘。
    pub fn step(&mut self, dt_ms: f64) -> bool {
        let target = match self.target {
            Some(target) => target,
            None => return false,
        };

        let diff = target - self.display;
        if diff.abs() < SCAN_CONVERGE_EPSILON {
            self.display = target;
            return false;
        }

        self.display += diff * (dt_ms / WORD_SCAN_SMOOTHING_MS).min(1.0);
        true
    }

    pub fn is_smoothing(&self) -> bool {
        match self.target {
            Some(target) => (target - self.display).abs() > SCAN_CONVERGE_EPSILON,
            None => false,
        }
    }
}

/// 水平滚动的目标位移：扫描头推到可视宽度的 65% 处才开始滚。
pub fn resolve_scroll_offset(
    natural_width: f64,
    viewport_width: f64,
    scan_target: Option<f64>,
    scan_display: f64,
) -> f64 {
    let overflow = (natural_width - viewport_width).max(0.0);
    if scan_target.is_none() || viewport_width <= 0.0 || overflow < 0.5 {
        return 0.0;
    }

    let scan_head = scan_display * natural_width;
    let anchor = viewport_width * HORIZONTAL_SCROLL_ANCHOR_RATIO;
    (scan_head - anchor).clamp(0.0, overflow)
}

/// 第二行不透明度随行内进度的微调（`updateSecondaryOpacity`）。
pub fn secondary_opacity(current: f64, line_progress: f64) -> f64 {
    let progress = if line_progress.is_finite() {
        line_progress.clamp(0.0, 1.0)
    } else {
        0.0
    };

    let target = SECONDARY_OPACITY_FLOOR + (1.0 - progress) * SECONDARY_OPACITY_SWING;
    current + (target - current) * SECONDARY_OPACITY_SMOOTHING
}
