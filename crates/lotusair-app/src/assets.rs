use image::imageops::FilterType;

pub const EARBUDS_PNG: &[u8] = include_bytes!("../assets/earbuds.png");
pub const CASE_PNG: &[u8] = include_bytes!("../assets/case.png");

pub fn decode_scaled_rgba(
    png_bytes: &[u8],
    target_px: u32,
) -> Result<(u32, u32, Vec<u8>), &'static str> {
    let decoded = image::load_from_memory(png_bytes)
        .map_err(|_| "Invalid PNG artwork")?
        .into_rgba8();
    let (src_w, src_h) = decoded.dimensions();
    let target = target_px.clamp(64, src_w.max(src_h));
    if src_w == target && src_h == target {
        return Ok((src_w, src_h, decoded.into_raw()));
    }

    // Premultiply RGB by alpha before Lanczos3 downscaling to prevent dark/gray edge fringes.
    let mut premul = decoded;
    for px in premul.pixels_mut() {
        let a = px[3] as f32 / 255.0;
        px[0] = (px[0] as f32 * a).round().clamp(0.0, 255.0) as u8;
        px[1] = (px[1] as f32 * a).round().clamp(0.0, 255.0) as u8;
        px[2] = (px[2] as f32 * a).round().clamp(0.0, 255.0) as u8;
    }

    let mut resized = image::imageops::resize(&premul, target, target, FilterType::Lanczos3);

    // Unpremultiply back to straight RGBA for Slint.
    for px in resized.pixels_mut() {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let inv_a = 255.0 / a as f32;
            px[0] = (px[0] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
            px[1] = (px[1] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
            px[2] = (px[2] as f32 * inv_a).round().clamp(0.0, 255.0) as u8;
        }
    }

    let (w, h) = resized.dimensions();
    Ok((w, h, resized.into_raw()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundled_artwork_is_high_resolution_png() {
        for png in [super::EARBUDS_PNG, super::CASE_PNG] {
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 768);
            assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 768);
        }
    }

    #[test]
    fn lanczos_scaling_produces_exact_target_dimensions() {
        let (w, h, raw) = super::decode_scaled_rgba(super::EARBUDS_PNG, 284).unwrap();
        assert_eq!((w, h), (284, 284));
        assert_eq!(raw.len(), 284 * 284 * 4);
        assert!(raw.chunks_exact(4).any(|px| px[3] > 200));
        assert!(raw.chunks_exact(4).any(|px| px[3] == 0));
    }

    #[test]
    fn invalid_png_is_rejected() {
        assert!(super::decode_scaled_rgba(b"not-a-png", 142).is_err());
    }
}
