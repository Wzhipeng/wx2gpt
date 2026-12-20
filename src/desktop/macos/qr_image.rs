//! In-memory QR rendering to an uncompressed 24-bit BMP. The image is only
//! handed to AppKit; it is never written to disk or logged.

const QUIET: usize = 4;

pub fn qr_bmp(content: &str, scale: usize) -> Option<Vec<u8>> {
    let code = qrcode::QrCode::new(content.as_bytes()).ok()?;
    let n = code.width();
    let colors = code.to_colors();
    let scale = scale.clamp(1, 16);
    let size = (n + 2 * QUIET) * scale;
    let row = size * 3;
    let pad = (4 - row % 4) % 4;
    let data_len = (row + pad) * size;
    let file_len = 54 + data_len;
    let mut out = Vec::with_capacity(file_len);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_len as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let dark = |mx: usize, my: usize| {
        (QUIET..QUIET + n).contains(&mx)
            && (QUIET..QUIET + n).contains(&my)
            && colors[(my - QUIET) * n + (mx - QUIET)] == qrcode::Color::Dark
    };
    // BMP rows are stored bottom-up.
    for y in (0..size).rev() {
        for x in 0..size {
            let v = if dark(x / scale, y / scale) {
                0u8
            } else {
                255u8
            };
            out.extend_from_slice(&[v, v, v]);
        }
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_valid_bmp() {
        let bmp = qr_bmp("https://liteapp.weixin.qq.com/q/example", 4).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(
            u32::from_le_bytes(bmp[2..6].try_into().unwrap()) as usize,
            bmp.len()
        );
        let w = i32::from_le_bytes(bmp[18..22].try_into().unwrap());
        assert!(w > 0 && w % 4 == 0);
        // The top-left pixel lies in the quiet zone and is white.
        assert!(bmp[54..].contains(&0) && bmp[54..].contains(&255));
    }
}
