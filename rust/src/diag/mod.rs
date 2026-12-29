//! 命令行自检：`--render-preview` 与 `--diagnose`。
//! 两者都必须在单实例检查之前跑完，否则程序已经开着时自检会被静默吞掉。

pub mod diagnose;
pub mod preview;
