//! 描画済みページの圧縮形式。
//!
//! 既定は可逆の LZ4。テキスト中心のページは LZ4 で十分小さくなる。写真の多いページは LZ4 の圧縮率が
//! 3 倍に届かないため、非可逆の JPEG（q95）も試し、LZ4 より小さい場合だけ採用する。
//! 形式は [`CompressedPage`] の列挙子で明示し、保存しているバイト列の長さをそのままキャッシュの計測に使う。

use std::sync::Arc;

use lz4_flex::block::{compress_prepend_size, decompress_size_prepended};
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// 非可逆形式の JPEG 品質。視覚的にほぼ差が出ない水準。
const JPEG_QUALITY: u8 = 95;
/// LZ4 の圧縮後サイズ × この倍率 >= 元サイズ のとき（圧縮率が 3 倍未満）だけ非可逆形式を試す。
const LOSSY_TRIGGER_RATIO: usize = 3;
const RGBA_BYTES_PER_PIXEL: usize = 4;

/// キャッシュに保存する描画済みページ。`Lz4` は RGBA のバイト列を可逆圧縮したもの（先頭に元長を持つ）、
/// `Jpeg` は RGB の JPEG（復号時に α=255 を付けて RGBA に戻す）。
/// The bytes sit behind an `Arc` because every decode request clones the
/// page to hand it to a decode lane; cloning must not copy megabytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CompressedPage {
    Lz4(Arc<[u8]>),
    Jpeg(Arc<[u8]>),
}

/// 1ページに使う圧縮方式。文書を開いている間は、最初に決めた方式を保持する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageCodec {
    Lz4,
    Jpeg,
}

impl CompressedPage {
    /// RGBA（α はすべて 255）のページを圧縮する。
    pub(crate) fn compress(rgba: &[u8], width: usize, height: usize) -> Self {
        Self::compress_with(rgba, width, height, encode_jpeg)
    }

    /// 圧縮方針の本体。`encode_lossy` は非可逆形式を試すときだけ呼ばれる。
    /// `None` を返した場合や LZ4 以上に大きい場合は LZ4 を残す。
    fn compress_with(
        rgba: &[u8],
        width: usize,
        height: usize,
        encode_lossy: impl FnOnce(&[u8], usize, usize) -> Option<Vec<u8>>,
    ) -> Self {
        let lz4 = compress_prepend_size(rgba);
        if lz4.len().saturating_mul(LOSSY_TRIGGER_RATIO) < rgba.len() || !is_opaque(rgba) {
            return Self::Lz4(lz4.into());
        }
        match encode_lossy(rgba, width, height) {
            Some(jpeg) if jpeg.len() < lz4.len() => Self::Jpeg(jpeg.into()),
            _ => Self::Lz4(lz4.into()),
        }
    }

    /// このページが採用している圧縮方式。
    pub(crate) fn codec(&self) -> PageCodec {
        match self {
            Self::Lz4(_) => PageCodec::Lz4,
            Self::Jpeg(_) => PageCodec::Jpeg,
        }
    }

    /// `pinned` に前回決めた方式があればそれを使い、なければ通常の方針で決める。
    /// 固定された JPEG が作れない場合（不透明でない、エンコード失敗）は LZ4 に戻す。
    pub(crate) fn compress_pinned(
        rgba: &[u8],
        width: usize,
        height: usize,
        pinned: Option<PageCodec>,
    ) -> Self {
        match pinned {
            None => Self::compress(rgba, width, height),
            Some(PageCodec::Lz4) => Self::Lz4(compress_prepend_size(rgba).into()),
            Some(PageCodec::Jpeg) => {
                if is_opaque(rgba)
                    && let Some(jpeg) = encode_jpeg(rgba, width, height)
                {
                    return Self::Jpeg(jpeg.into());
                }
                Self::Lz4(compress_prepend_size(rgba).into())
            }
        }
    }

    /// キャッシュ上のバイト数（保存している列の長さ）。
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Lz4(bytes) | Self::Jpeg(bytes) => bytes.len(),
        }
    }

    /// `width` × `height` の RGBA を復元する。壊れたデータは `Err` を返し、パニックしない。
    pub(crate) fn decode_rgba(&self, width: usize, height: usize) -> Result<Vec<u8>, String> {
        let rgba = match self {
            Self::Lz4(bytes) => {
                decompress_size_prepended(bytes).map_err(|error| error.to_string())?
            }
            Self::Jpeg(bytes) => decode_jpeg(bytes, width, height)?,
        };
        if rgba.len() != width * height * RGBA_BYTES_PER_PIXEL {
            return Err("圧縮データの大きさが一致しません".to_string());
        }
        Ok(rgba)
    }
}

/// 非可逆形式は α を持てないため、全画素が不透明のときだけ使う。
/// 描画は白背景で行うので通常は常に不透明になる。
fn is_opaque(rgba: &[u8]) -> bool {
    rgba.as_chunks::<RGBA_BYTES_PER_PIXEL>()
        .0
        .iter()
        .all(|pixel| pixel[3] == u8::MAX)
}

fn encode_jpeg(rgba: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    let width = u16::try_from(width).ok()?;
    let height = u16::try_from(height).ok()?;
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, JPEG_QUALITY)
        .encode(rgba, width, height, jpeg_encoder::ColorType::Rgba)
        .ok()?;
    Some(out)
}

fn decode_jpeg(bytes: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(std::io::Cursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|error| error.to_string())?;
    let (decoded_width, decoded_height) = decoder
        .dimensions()
        .ok_or_else(|| "JPEG の大きさを取得できませんでした".to_string())?;
    if (decoded_width, decoded_height) != (width, height) {
        return Err("JPEG の大きさが一致しません".to_string());
    }
    decoder.decode().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
