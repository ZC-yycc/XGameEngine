//! 基色贴图数据：glTF 的 `baseColorTexture` 解成 RGBA8，供 GPU 采样。

use std::sync::Arc;

/// 8-bit sRGB 的 RGBA8 贴图（每像素 4 字节，按行优先）。
#[derive(Clone, Debug, PartialEq)]
pub struct TextureData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl TextureData {
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(
            Some(rgba.len()),
            (width as usize)
                .checked_mul(height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
        );
        Self {
            width,
            height,
            rgba,
        }
    }

    /// 1×1 白纹理：没有贴图的模型也走同一条采样路径，值恒为 1。
    pub fn white() -> Arc<Self> {
        Arc::new(Self::from_rgba(1, 1, vec![255; 4]))
    }

    /// 从 PNG 字节解码（glTF 的 `image.uri` / GLB 内嵌 image 都走这里）。
    ///
    /// 与 `image.rs` 相同，只认 8-bit；gRPC 素材（Fox 的 Texture.png）就是 8-bit RGB。
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder
            .read_info()
            .map_err(|err| format!("PNG 头解析失败：{err}"))?;
        let mut buffer = vec![0; reader.output_buffer_size()];
        let info = reader
            .next_frame(&mut buffer)
            .map_err(|err| format!("PNG 解码失败：{err}"))?;
        if info.bit_depth != png::BitDepth::Eight {
            return Err(format!("PNG 只支持 8-bit，得到 {:?}", info.bit_depth));
        }
        let pixels_len = info.buffer_size();
        let rgba_len = (info.width as usize)
            .checked_mul(info.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or("PNG 尺寸溢出")?;
        // RGBA8 的 PNG 解码输出就是行优先 RGBA 且无行填充：长度自洽时直接移交
        // 解码缓冲，省掉第二份 16.8 MiB 分配 + 整张拷贝（S5 预取热路径单次 load
        // 实测约省 2.5–3.5 ms，也少占一份瞬时内存）。只复用恰好等长的缓冲，避免
        // APNG 子帧把一整张画布的闲置容量带进按像素字节数计量的缓存。
        if matches!(info.color_type, png::ColorType::Rgba)
            && pixels_len == rgba_len
            && buffer.len() == rgba_len
        {
            return Ok(Self::from_rgba(info.width, info.height, buffer));
        }
        let pixels = buffer.get(..pixels_len).ok_or("PNG 像素缓冲不足")?;
        let mut rgba = Vec::with_capacity(rgba_len);
        match info.color_type {
            png::ColorType::Rgba => rgba.extend_from_slice(pixels),
            png::ColorType::Rgb => {
                for pixel in pixels.chunks_exact(3) {
                    rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
                }
            }
            png::ColorType::Grayscale => {
                for value in pixels {
                    rgba.extend_from_slice(&[*value, *value, *value, 255]);
                }
            }
            other => return Err(format!("PNG 颜色类型不支持：{other:?}")),
        }
        if rgba.len() != rgba_len {
            return Err("PNG 像素长度与尺寸不一致".to_owned());
        }
        Ok(Self::from_rgba(info.width, info.height, rgba))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_png(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(color);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("写 PNG 头");
            writer.write_image_data(data).expect("写 PNG 像素");
        }
        out
    }

    /// RGBA8 零拷贝分支必须与旧路径逐字节一致：含 alpha 非 255 的像素，防止把
    /// RGBA 误当 RGB 展开或丢 alpha；旧路径是 `extend_from_slice(pixels)`。
    #[test]
    fn from_png_rgba8_is_byte_exact() {
        let pixels = vec![
            255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 10, 20, 30, 40, 1, 2, 3, 4, 250, 251,
            252, 253,
        ];
        let png = encode_png(3, 2, png::ColorType::Rgba, &pixels);
        let decoded = TextureData::from_png(&png).expect("解码 RGBA8 PNG");
        assert_eq!((decoded.width, decoded.height), (3, 2));
        assert_eq!(
            decoded.rgba, pixels,
            "RGBA8 解码结果必须与原始像素逐字节相同"
        );
    }

    /// RGB8 仍走逐像素补 alpha 的安全路径，不能被零拷贝分支误吞（Fox 素材即 RGB）。
    #[test]
    fn from_png_rgb8_still_expands_to_rgba() {
        let rgb = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 12, 34, 56];
        let png = encode_png(2, 2, png::ColorType::Rgb, &rgb);
        let decoded = TextureData::from_png(&png).expect("解码 RGB8 PNG");
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(
            decoded.rgba,
            vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 12, 34, 56, 255]
        );
    }
}
