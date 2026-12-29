//! Offline OCR powered by `Windows.Media.Ocr` (zero cloud upload, zero external model files).

use std::path::Path;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

use crate::memory::media::{encode_bmp_bytes, BgraImage};

pub fn run_ocr_on_bytes(image_bytes: &[u8]) -> Result<String, String> {
    if image_bytes.is_empty() {
        return Err("empty image data".into());
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let stream = InMemoryRandomAccessStream::new().map_err(|e| e.to_string())?;
    let writer = DataWriter::CreateDataWriter(&stream).map_err(|e| e.to_string())?;
    writer.WriteBytes(image_bytes).map_err(|e| e.to_string())?;
    let _ = writer
        .StoreAsync()
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;
    let _ = writer
        .FlushAsync()
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;
    stream.Seek(0).map_err(|e| e.to_string())?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;
    let software_bitmap = decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "No Windows OCR language pack installed".to_string())?;
    let result = engine
        .RecognizeAsync(&software_bitmap)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;

    let lines = result.Lines().map_err(|e| e.to_string())?;
    let count = lines.Size().unwrap_or(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Ok(line) = lines.GetAt(i) {
            if let Ok(t) = line.Text() {
                let s = t.to_string();
                if !s.trim().is_empty() {
                    out.push(s);
                }
            }
        }
    }
    let text = if out.is_empty() {
        result.Text().map(|t| t.to_string()).unwrap_or_default()
    } else {
        out.join("\n")
    };
    Ok(text)
}

pub fn run_ocr_on_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read image failed: {e}"))?;
    run_ocr_on_bytes(&bytes)
}

pub fn run_ocr_on_bgra(img: &BgraImage) -> Result<String, String> {
    let bmp = encode_bmp_bytes(img);
    run_ocr_on_bytes(&bmp)
}
