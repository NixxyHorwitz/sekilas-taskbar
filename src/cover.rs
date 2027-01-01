//! Mengubah gambar sampul apa pun menjadi persegi kecil, dengan dekoder bawaan Windows.

use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::core::{Interface, Result};

/// Sisi persegi dalam piksel. Cukup tajam sampai skala layar 200%.
const SMALL: u32 = 72;
const LARGE: u32 = 192;

/// Gambar dalam ARGB premultiplied, baris demi baris. Sampul lagu selalu persegi.
#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    /// Lebarnya. Tingginya mengikuti banyaknya piksel.
    pub side: u32,
    pub pixels: Vec<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Cover {
    /// Untuk taskbar.
    pub small: Picture,
    /// Untuk pop-up.
    pub large: Picture,
}

impl Cover {
    /// Warna rata-rata, 0xRRGGBB.
    pub fn tint(&self) -> u32 {
        let pixels = &self.small.pixels;
        let channel = |shift: u32| pixels.iter().map(|p| p >> shift & 0xFF).sum::<u32>() / pixels.len() as u32;
        channel(16) << 16 | channel(8) << 8 | channel(0)
    }
}

/// Harus dipanggil di thread yang sudah menyiapkan COM.
pub fn decode(stream: &IStream) -> Result<Cover> {
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let decoder = factory.CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        Ok(Cover { small: square(&factory, &frame, SMALL)?, large: square(&factory, &frame, LARGE)? })
    }
}

fn square(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode, side: u32) -> Result<Picture> {
    unsafe {
        let (mut width, mut height) = (0, 0);
        frame.GetSize(&mut width, &mut height)?;

        // Sisi pendek dipaskan, lalu bagian tengahnya yang diambil. Sampul video biasanya lebar.
        let short = width.min(height).max(1);
        let fit = |length: u32| (u64::from(length) * u64::from(side)).div_ceil(short.into()).max(side.into()) as u32;
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(frame, fit(width), fit(height), WICBitmapInterpolationModeFant)?;
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            &scaler.cast::<IWICBitmapSource>()?,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let area = WICRect {
            X: ((fit(width) - side) / 2) as i32,
            Y: ((fit(height) - side) / 2) as i32,
            Width: side as i32,
            Height: side as i32,
        };
        let mut bytes = vec![0u8; (side * side * 4) as usize];
        converter.CopyPixels(&area, side * 4, &mut bytes)?;
        let pixels = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        Ok(Picture { side, pixels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::SHCreateMemStream;

    #[test]
    fn wide_images_are_cropped_to_the_middle() {
        // BMP 24-bit 288 x 72: sepertiga merah, hijau di tengah, lalu biru.
        let (width, height) = (288u32, 72u32);
        let mut bmp = b"BM".to_vec();
        for value in [54 + width * 3 * height, 0, 54, 40, width, height, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            bmp.extend(value.to_le_bytes());
        }
        for _ in 0..height {
            for x in 0..width {
                bmp.extend(match x * 3 / width { 0 => [0, 0, 255], 1 => [0, 255, 0], _ => [255, 0, 0] });
            }
        }
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let cover = decode(&unsafe { SHCreateMemStream(Some(&bmp)) }.unwrap()).unwrap();
        for (picture, side) in [(&cover.small, SMALL), (&cover.large, LARGE)] {
            assert_eq!((picture.side, picture.pixels.len()), (side, (side * side) as usize));
        }
        assert!(cover.small.pixels.iter().all(|&p| p == 0xFF00FF00));
        assert_eq!(cover.tint(), 0x00FF00);

        let broken = unsafe { SHCreateMemStream(Some(b"bukan gambar")) }.unwrap();
        assert!(decode(&broken).is_err());
    }
}
