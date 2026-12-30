//! Direct2D / DirectWrite 设备与资源：32bpp 预乘 DIB、`ID2D1DCRenderTarget`、文本格式与文本段。
//!
//! 管线选型来自交接文档 §6.2：DIB + `BindDC` 作画 + `UpdateLayeredWindow(ULW_ALPHA)` 提交，
//! 不用 swapchain，也不用与分层窗口不兼容的 `ID2D1HwndRenderTarget`。
//! 文字抗锯齿固定 `GRAYSCALE`：ClearType 在每像素透明的分层窗口上不成立。

use std::ffi::c_void;
use std::mem::ManuallyDrop;

use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory, ID2D1Geometry,
    ID2D1GradientStopCollection, ID2D1Layer, ID2D1LinearGradientBrush, ID2D1RenderTarget,
    ID2D1RoundedRectangleGeometry, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
    IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, BI_RGB,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::util::WideStr;

/// 文本排版用的上限：只要不换行，这个值永远碰不到。
const LAYOUT_EXTENT: f32 = 100_000.0;

pub struct Devices {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory,
}

impl Devices {
    pub fn new() -> windows::core::Result<Self> {
        let d2d = unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self { d2d, dwrite })
    }
}

/// 一块 32bpp 预乘 ARGB 的顶向下 DIB，内存直接可读写。
pub struct PlainDib {
    width: u32,
    height: u32,
    hdc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
}

impl PlainDib {
    pub fn new(width: u32, height: u32) -> windows::core::Result<Self> {
        let width = width.max(1);
        let height = height.max(1);

        let hdc = unsafe { CreateCompatibleDC(None) };
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            // 负高度 = 顶向下，内存里的第一行就是画面最上面一行。
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = unsafe {
            CreateDIBSection(Some(hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?
        };
        let previous = unsafe { SelectObject(hdc, HGDIOBJ(bitmap.0)) };

        Ok(Self {
            width,
            height,
            hdc,
            bitmap,
            previous,
            bits: bits as *mut u8,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn hdc(&self) -> HDC {
        self.hdc
    }

    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, self.width as usize * self.height as usize * 4) }
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, self.width as usize * self.height as usize * 4)
        }
    }
}

impl Drop for PlainDib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.previous);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.hdc);
        }
    }
}

/// 一块可以作画的 DIB：DC 渲染目标绑定在上面，画完直接读它的像素做合成或提交。
pub struct Surface {
    dib: PlainDib,
    target: ID2D1RenderTarget,
    _dc_target: ID2D1DCRenderTarget,
}

impl Surface {
    /// `pixels_per_dip` 是每 DIP 的物理像素数：目标设成 96 × scale，于是所有绘制坐标都用 DIP。
    pub fn new(devices: &Devices, width: u32, height: u32, pixels_per_dip: f64) -> windows::core::Result<Self> {
        let dib = PlainDib::new(width, height)?;
        let dpi = (96.0 * pixels_per_dip) as f32;

        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };

        let dc_target = unsafe { devices.d2d.CreateDCRenderTarget(&properties)? };
        let bounds = RECT {
            left: 0,
            top: 0,
            right: dib.width() as i32,
            bottom: dib.height() as i32,
        };
        unsafe { dc_target.BindDC(dib.hdc(), &bounds)? };

        let target: ID2D1RenderTarget = dc_target.cast()?;
        unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.SetDpi(dpi, dpi);
        }

        Ok(Self {
            dib,
            target,
            _dc_target: dc_target,
        })
    }

    pub fn dib(&self) -> &PlainDib {
        &self.dib
    }

    pub fn target(&self) -> &ID2D1RenderTarget {
        &self.target
    }

    pub fn begin(&self) {
        unsafe { self.target.BeginDraw() };
    }

    pub fn end(&self) -> windows::core::Result<()> {
        unsafe { self.target.EndDraw(None, None) }
    }
}

/// 文本格式的键：字体族、字重、斜体、字号。
#[derive(Clone, Debug, PartialEq)]
pub struct FontKey {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub size: f64,
}

/// 一段排好版的文本及其度量。
pub struct Layout {
    pub layout: IDWriteTextLayout,
    pub width: f64,
    pub height: f64,
}

/// 文本段：位置 + 排好版的文本。
pub struct TextRun {
    pub layout: IDWriteTextLayout,
    pub x: f64,
}

/// 一行要画的全部文本段。
#[derive(Default)]
pub struct RunSet {
    pub runs: Vec<TextRun>,
    pub width: f64,
    pub height: f64,
}

pub struct TextEngine {
    dwrite: IDWriteFactory,
    formats: Vec<(FontKey, IDWriteTextFormat)>,
}

impl TextEngine {
    pub fn new(dwrite: IDWriteFactory) -> Self {
        Self {
            dwrite,
            formats: Vec::new(),
        }
    }

    fn format(&mut self, key: &FontKey) -> windows::core::Result<IDWriteTextFormat> {
        if let Some((_, cached)) = self.formats.iter().find(|(candidate, _)| candidate == key) {
            return Ok(cached.clone());
        }

        let family = WideStr::new(&key.family);
        let locale = WideStr::new("");
        let format = unsafe {
            self.dwrite.CreateTextFormat(
                family.as_pcwstr(),
                None::<&IDWriteFontCollection>,
                if key.bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                if key.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
                DWRITE_FONT_STRETCH_NORMAL,
                key.size as f32,
                locale.as_pcwstr(),
            )?
        };

        unsafe {
            // 永不换行：截断一律自己做（见交接文档 §6.4），DirectWrite 的 trimming 不参与。
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
        }

        self.formats.push((key.clone(), format.clone()));
        Ok(format)
    }

    pub fn layout(&mut self, text: &str, key: &FontKey) -> windows::core::Result<Layout> {
        let format = self.format(key)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe {
            self.dwrite
                .CreateTextLayout(&utf16, &format, LAYOUT_EXTENT, LAYOUT_EXTENT)?
        };

        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };

        Ok(Layout {
            layout,
            width: metrics.widthIncludingTrailingWhitespace as f64,
            height: metrics.height as f64,
        })
    }

    pub fn measure_width(&mut self, text: &str, key: &FontKey) -> f64 {
        if text.is_empty() {
            return 0.0;
        }

        self.layout(text, key).map(|layout| layout.width).unwrap_or(0.0)
    }

    /// 构建一行的文本段。字距为 0 时整串一段；字距大于 0 时退化成"每字一段 + 手工推进"
    /// （DirectWrite 的 `IDWriteTextLayout` 没有字距属性，这是唯一能做出 letter-spacing 的办法）。
    /// 省略号是自己截的：不设宽度上限，放不下就找出能放下的最长前缀再接一个 `…`。
    pub fn build_runs(
        &mut self,
        text: &str,
        key: &FontKey,
        spacing_px: f64,
        available_width: f64,
        trim: bool,
    ) -> windows::core::Result<RunSet> {
        let mut result = RunSet::default();
        if text.is_empty() {
            return Ok(result);
        }

        let spacing_px = spacing_px.max(0.0);
        let characters: Vec<char> = text.chars().collect();
        let per_character = spacing_px > 0.01;

        let mut char_widths = Vec::new();
        if per_character {
            for character in &characters {
                char_widths.push(self.measure_width(&character.to_string(), key));
            }
        }

        let mut keep = characters.len();
        if trim && available_width > 0.0 {
            // 整串放得下就一个字都不截：省略号的预算只在真的放不下时才扣，
            // 否则「块宽正好等于文字宽」（曲目信息块的自适应宽度就是这样）会凭空多出一个省略号。
            let natural_width = if per_character {
                char_widths.iter().sum::<f64>()
                    + spacing_px * char_widths.len().saturating_sub(1) as f64
            } else {
                self.measure_width(text, key)
            };

            if natural_width > available_width {
                let ellipsis_width = self.measure_width("…", key);
                let budget = (available_width - ellipsis_width).max(0.0);
                keep = self.longest_prefix_that_fits(&characters, &char_widths, spacing_px, budget, key);
            }
        }

        if per_character {
            let mut x = 0.0;
            let mut height: f64 = 0.0;
            for (index, character) in characters.iter().take(keep).enumerate() {
                let layout = self.layout(&character.to_string(), key)?;
                height = height.max(layout.height);
                result.runs.push(TextRun { layout: layout.layout, x });
                x += char_widths[index] + spacing_px;
            }

            result.width = (x - spacing_px).max(0.0);
            result.height = if height > 0.0 { height } else { key.size };
        } else {
            let shown: String = characters.iter().take(keep).collect();
            let layout = self.layout(&shown, key)?;
            result.width = layout.width;
            result.height = layout.height;
            result.runs.push(TextRun { layout: layout.layout, x: 0.0 });
        }

        if trim && keep < characters.len() {
            let ellipsis = self.layout("…", key)?;
            result.runs.push(TextRun {
                layout: ellipsis.layout,
                x: result.width,
            });
            result.width += ellipsis.width;
            result.height = result.height.max(ellipsis.height);
        }

        Ok(result)
    }

    fn longest_prefix_that_fits(
        &mut self,
        characters: &[char],
        char_widths: &[f64],
        spacing_px: f64,
        budget: f64,
        key: &FontKey,
    ) -> usize {
        if budget <= 0.0 {
            return 0;
        }

        if spacing_px > 0.01 {
            let mut right = 0.0;
            for (index, width) in char_widths.iter().enumerate() {
                right += if index > 0 { spacing_px } else { 0.0 } + width;
                if right > budget {
                    return index;
                }
            }

            return characters.len();
        }

        let mut low = 0usize;
        let mut high = characters.len();
        while low < high {
            let middle = (low + high + 1) / 2;
            let prefix: String = characters[..middle].iter().collect();
            if self.measure_width(&prefix, key) <= budget {
                low = middle;
            } else {
                high = middle - 1;
            }
        }

        low
    }
}

/// 实心画刷（以 `ID2D1Brush` 形式持有，直接喂给 `DrawTextLayout`）。
pub fn solid_brush(target: &ID2D1RenderTarget, color: D2D1_COLOR_F) -> windows::core::Result<ID2D1Brush> {
    let brush: ID2D1SolidColorBrush = unsafe { target.CreateSolidColorBrush(&color, None)? };
    brush.cast()
}

/// 一条从 `start` 到 `end` 的透明度渐变，用作逐字擦亮的遮罩。
pub fn alpha_gradient_brush(
    target: &ID2D1RenderTarget,
    start: Vector2,
    end: Vector2,
    stops: &[(f32, f32)],
) -> windows::core::Result<ID2D1Brush> {
    use windows::Win32::Graphics::Direct2D::Common::D2D1_GRADIENT_STOP;

    let gradient_stops: Vec<D2D1_GRADIENT_STOP> = stops
        .iter()
        .map(|(position, alpha)| D2D1_GRADIENT_STOP {
            position: *position,
            color: D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: *alpha,
            },
        })
        .collect();

    let collection: ID2D1GradientStopCollection = unsafe {
        target.CreateGradientStopCollection(&gradient_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?
    };

    let properties = windows::Win32::Graphics::Direct2D::D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: start,
        endPoint: end,
    };
    let brush: ID2D1LinearGradientBrush =
        unsafe { target.CreateLinearGradientBrush(&properties, None, &collection)? };
    brush.cast()
}

/// 用一条渐变当遮罩压住接下来的绘制（逐字擦亮的第二遍）。
pub fn push_opacity_mask_layer(
    target: &ID2D1RenderTarget,
    bounds: D2D_RECT_F,
    mask: &ID2D1Brush,
) -> windows::core::Result<()> {
    let parameters = D2D1_LAYER_PARAMETERS {
        contentBounds: bounds,
        geometricMask: ManuallyDrop::new(None),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: 1.0,
        opacityBrush: ManuallyDrop::new(Some(mask.clone())),
        layerOptions: D2D1_LAYER_OPTIONS_NONE,
    };

    unsafe { target.PushLayer(&parameters, None::<&ID2D1Layer>) };
    Ok(())
}

/// 用一个几何图形当遮罩压住接下来的绘制（封面的圆角裁剪）。
pub fn push_geometry_mask_layer(
    target: &ID2D1RenderTarget,
    bounds: D2D_RECT_F,
    mask: &ID2D1Geometry,
) -> windows::core::Result<()> {
    let parameters = D2D1_LAYER_PARAMETERS {
        contentBounds: bounds,
        geometricMask: ManuallyDrop::new(Some(mask.clone())),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: 1.0,
        opacityBrush: ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS_NONE,
    };

    unsafe { target.PushLayer(&parameters, None::<&ID2D1Layer>) };
    Ok(())
}

/// 圆角矩形几何（封面裁剪用）。
pub fn rounded_rectangle_geometry(
    devices: &Devices,
    bounds: D2D_RECT_F,
    radius: f32,
) -> windows::core::Result<ID2D1Geometry> {
    let rounded = D2D1_ROUNDED_RECT {
        rect: bounds,
        radiusX: radius,
        radiusY: radius,
    };

    let geometry: ID2D1RoundedRectangleGeometry =
        unsafe { devices.d2d.CreateRoundedRectangleGeometry(&rounded)? };
    geometry.cast()
}

/// 画一段文本。
pub fn draw_layout(target: &ID2D1RenderTarget, layout: &IDWriteTextLayout, x: f64, y: f64, brush: &ID2D1Brush) {
    unsafe {
        target.DrawTextLayout(
            Vector2::new(x as f32, y as f32),
            layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
    }
}

/// 画一个矩形（封面色块、进度条底）。
pub fn fill_rectangle(target: &ID2D1RenderTarget, bounds: D2D_RECT_F, brush: &ID2D1Brush) {
    unsafe { target.FillRectangle(&bounds, brush) };
}

/// 画一个圆角矩形（按钮悬停/按下底板、悬停提示胶囊）。
pub fn fill_rounded_rectangle(
    target: &ID2D1RenderTarget,
    bounds: D2D_RECT_F,
    radius: f32,
    brush: &ID2D1Brush,
) {
    let rounded = D2D1_ROUNDED_RECT {
        rect: bounds,
        radiusX: radius,
        radiusY: radius,
    };
    unsafe { target.FillRoundedRectangle(&rounded, brush) };
}

/// 从 32bpp 预乘 BGRA 像素创建 Direct2D 位图。
pub fn create_bitmap(
    target: &ID2D1RenderTarget,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> windows::core::Result<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let size = D2D_SIZE_U { width, height };
    unsafe { target.CreateBitmap(size, Some(pixels.as_ptr() as *const c_void), width * 4, &props) }
}

/// 绘制位图到目标区域（带透明度）。
pub fn draw_bitmap(
    target: &ID2D1RenderTarget,
    bitmap: &ID2D1Bitmap,
    dest: D2D_RECT_F,
    opacity: f64,
) {
    unsafe {
        target.DrawBitmap(
            bitmap,
            Some(&dest),
            opacity.clamp(0.0, 1.0) as f32,
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            None,
        );
    }
}

pub fn rect_f(left: f64, top: f64, right: f64, bottom: f64) -> D2D_RECT_F {
    D2D_RECT_F {
        left: left as f32,
        top: top as f32,
        right: right as f32,
        bottom: bottom as f32,
    }
}

pub fn scale_around(scale: f64, center_x: f64, center_y: f64) -> Matrix3x2 {
    Matrix3x2::scale_around(scale as f32, scale as f32, Vector2::new(center_x as f32, center_y as f32))
}
