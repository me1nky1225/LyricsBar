//! 封面缩略图读取与 WIC 解码/缩放（最长边 ≤ 128px，32bpp 预乘 BGRA）。

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapDecoder,
    IWICBitmapFrameDecode, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::core::Interface;

use super::CoverImage;
use crate::log;

pub const DEFAULT_MAX_EDGE_PIXELS: u32 = 128;

/// 从 WinRT `IRandomAccessStreamReference` 读取原始图片字节。
pub fn read_thumbnail_bytes(reference: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = reference.OpenReadAsync().ok()?.get().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 16 * 1024 * 1024 {
        return None;
    }
    let size_u32 = size as u32;
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size_u32).ok()?.get().ok()?;
    if loaded == 0 {
        return None;
    }
    let mut bytes = vec![0u8; loaded as usize];
    if reader.ReadBytes(&mut bytes).is_err() {
        return None;
    }
    Some(bytes)
}

/// 用 WIC 将图片字节解码并缩放到最长边不超过 `max_edge` 的预乘 BGRA 像素缓冲区。
pub fn decode_cover_bytes(bytes: &[u8], max_edge: u32) -> Option<CoverImage> {
    if bytes.is_empty() {
        return None;
    }

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| log::warn(log::category::COVER, format!("WIC 工厂创建失败: {e}")))
                .ok()?;

        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;

        let decoder: IWICBitmapDecoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .map_err(|e| log::warn(log::category::COVER, format!("WIC 解码封面失败: {e}")))
            .ok()?;

        let frame: IWICBitmapFrameDecode = decoder.GetFrame(0).ok()?;
        let mut width = 0u32;
        let mut height = 0u32;
        frame.GetSize(&mut width, &mut height).ok()?;
        if width == 0 || height == 0 {
            return None;
        }

        let longest = width.max(height);
        let (target_w, target_h, source): (u32, u32, IWICBitmapSource) =
            if max_edge > 0 && longest > max_edge {
                let scale = max_edge as f64 / longest as f64;
                let nw = ((width as f64 * scale).round() as u32).max(1);
                let nh = ((height as f64 * scale).round() as u32).max(1);
                let scaler = factory.CreateBitmapScaler().ok()?;
                scaler
                    .Initialize(&frame, nw, nh, WICBitmapInterpolationModeFant)
                    .ok()?;
                (nw, nh, scaler.cast().ok()?)
            } else {
                (width, height, frame.cast().ok()?)
            };

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = target_w * 4;
        let mut pixels = vec![0u8; (stride * target_h) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .ok()?;

        Some(CoverImage {
            width: target_w,
            height: target_h,
            pixels,
            raw_len: bytes.len(),
        })
    }
}
