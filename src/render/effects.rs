//! 分层窗口上的阴影与磨砂。
//!
//! `ID2D1DCRenderTarget` 没有 `CreateEffect`，而带效果的 `ID2D1DeviceContext` 要拖进一整套 D3D11 设备，
//! 内存上不划算；阴影与磨砂又只是对"自己画的那层内容"做模糊（分层窗口拿不到背后的桌面像素），
//! 所以这两件事直接在预乘 BGRA 缓冲上用 CPU 做：一层只有几百乘几十像素，三次盒式模糊的开销可以忽略。

/// 三次盒式模糊逼近高斯所需的窗口半径。
pub fn box_radius_for_sigma(sigma: f64) -> usize {
    if sigma <= 0.0 {
        return 0;
    }

    // 三次盒式模糊的方差等于 3 * ((w² - 1) / 12)，令它等于 σ² 解出窗口宽 w。
    let window = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt().round().max(1.0) as usize;
    (window - 1) / 2
}

/// 对预乘 BGRA 缓冲做 `passes` 次可分离盒式模糊；边界外一律按全透明处理。
pub fn blur(source: &[u8], width: usize, height: usize, radius: usize, passes: usize) -> Vec<u8> {
    if radius == 0 || passes == 0 || width == 0 || height == 0 {
        return source.to_vec();
    }

    let mut current = source.to_vec();
    let mut scratch = vec![0u8; source.len()];
    for _ in 0..passes {
        box_blur_horizontal(&current, &mut scratch, width, height, radius);
        box_blur_vertical(&scratch, &mut current, width, height, radius);
    }

    current
}

/// 由一层内容的 alpha 造出它的投影：黑色、模糊、按 `opacity` 打折。
pub fn shadow(source: &[u8], width: usize, height: usize, sigma: f64, opacity: f64) -> Vec<u8> {
    let mut mask = vec![0u8; source.len()];
    for (index, pixel) in source.chunks_exact(4).enumerate() {
        mask[index * 4 + 3] = pixel[3];
    }

    let mut blurred = blur(&mask, width, height, box_radius_for_sigma(sigma), 3);
    let factor = opacity.clamp(0.0, 1.0);
    for pixel in blurred.chunks_exact_mut(4) {
        pixel[3] = (pixel[3] as f64 * factor).round().clamp(0.0, 255.0) as u8;
    }

    blurred
}

/// 把一层按"over"合成到目标缓冲上（预乘 alpha），可带整体不透明度。
#[allow(clippy::too_many_arguments)]
pub fn composite(
    destination: &mut [u8],
    destination_width: usize,
    destination_height: usize,
    source: &[u8],
    source_width: usize,
    source_height: usize,
    offset_x: i32,
    offset_y: i32,
    opacity: f64,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }

    for source_y in 0..source_height {
        let target_y = offset_y + source_y as i32;
        if target_y < 0 || target_y as usize >= destination_height {
            continue;
        }

        for source_x in 0..source_width {
            let target_x = offset_x + source_x as i32;
            if target_x < 0 || target_x as usize >= destination_width {
                continue;
            }

            let source_index = (source_y * source_width + source_x) * 4;
            let target_index = (target_y as usize * destination_width + target_x as usize) * 4;

            let source_alpha = source[source_index + 3] as f64 / 255.0 * opacity;
            if source_alpha <= 0.0 {
                continue;
            }

            let keep = 1.0 - source_alpha;
            for channel in 0..4 {
                let value = source[source_index + channel] as f64 * opacity
                    + destination[target_index + channel] as f64 * keep;
                destination[target_index + channel] = value.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// 在目标缓冲上按"over"填一个矩形（预乘 BGRA）。
#[allow(clippy::too_many_arguments)]
pub fn fill_rect_over(
    destination: &mut [u8],
    destination_width: usize,
    destination_height: usize,
    x: i32,
    y: i32,
    rect_width: i32,
    rect_height: i32,
    color: [u8; 4],
    opacity: f64,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 || rect_width <= 0 || rect_height <= 0 {
        return;
    }

    let source_alpha = color[3] as f64 / 255.0 * opacity;
    let keep = 1.0 - source_alpha;
    for row in 0..rect_height {
        let target_y = y + row;
        if target_y < 0 || target_y as usize >= destination_height {
            continue;
        }

        for column in 0..rect_width {
            let target_x = x + column;
            if target_x < 0 || target_x as usize >= destination_width {
                continue;
            }

            let index = (target_y as usize * destination_width + target_x as usize) * 4;
            for channel in 0..4 {
                let value = color[channel] as f64 * opacity + destination[index + channel] as f64 * keep;
                destination[index + channel] = value.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

/// 整幅覆盖（预览用的不透明底色）。
pub fn fill_all(destination: &mut [u8], color: [u8; 4]) {
    for pixel in destination.chunks_exact_mut(4) {
        pixel.copy_from_slice(&color);
    }
}

fn box_blur_horizontal(source: &[u8], destination: &mut [u8], width: usize, height: usize, radius: usize) {
    let window = (radius * 2 + 1) as i32;
    for y in 0..height {
        let row = y * width * 4;
        for x in 0..width {
            let mut sums = [0i32; 4];
            for offset in -(radius as i32)..=(radius as i32) {
                let sample_x = x as i32 + offset;
                if sample_x < 0 || sample_x as usize >= width {
                    continue;
                }

                let index = row + sample_x as usize * 4;
                for channel in 0..4 {
                    sums[channel] += source[index + channel] as i32;
                }
            }

            let index = row + x * 4;
            for channel in 0..4 {
                destination[index + channel] = (sums[channel] / window) as u8;
            }
        }
    }
}

fn box_blur_vertical(source: &[u8], destination: &mut [u8], width: usize, height: usize, radius: usize) {
    let window = (radius * 2 + 1) as i32;
    for y in 0..height {
        for x in 0..width {
            let mut sums = [0i32; 4];
            for offset in -(radius as i32)..=(radius as i32) {
                let sample_y = y as i32 + offset;
                if sample_y < 0 || sample_y as usize >= height {
                    continue;
                }

                let index = (sample_y as usize * width + x) * 4;
                for channel in 0..4 {
                    sums[channel] += source[index + channel] as i32;
                }
            }

            let index = (y * width + x) * 4;
            for channel in 0..4 {
                destination[index + channel] = (sums[channel] / window) as u8;
            }
        }
    }
}
