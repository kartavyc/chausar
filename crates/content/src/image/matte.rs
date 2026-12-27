//! Background removal with a local ONNX saliency model (U²-Net family), run in-process with tract
//! (pure Rust, MIT/Apache-2.0). The model file is fetched only after the owner agrees.

use chausar_kernel::{Error, Result};
use image::{GrayImage, RgbaImage, imageops, imageops::FilterType};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tract_onnx::prelude::*;

type Plan = Arc<TypedRunnableModel>;
static MODELS: Mutex<Option<HashMap<PathBuf, (Plan, usize)>>> = Mutex::new(None);

fn load(path: &Path) -> Result<(Plan, usize)> {
    if let Some(hit) = MODELS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(path).cloned())) {
        return Ok(hit);
    }
    let model = tract_onnx::onnx().model_for_path(path).map_err(|e| bad(path, e))?;
    // U²-Net and its small variant take 320×320.
    let size = 320usize;
    let plan = model
        .with_input_fact(0, f32::fact([1, 3, size, size]).into())
        .and_then(|m| m.into_optimized())
        .and_then(|m| m.into_runnable())
        .map_err(|e| bad(path, e))?;
    let plan: Plan = plan;
    if let Ok(mut m) = MODELS.lock() {
        m.get_or_insert_with(HashMap::new).insert(path.to_path_buf(), (plan.clone(), size));
    }
    Ok((plan, size))
}

fn bad(path: &Path, e: impl std::fmt::Display) -> Error {
    Error::internal(format!("model {}: {e}", path.display()))
}

/// A mask the size of `img`: 255 keeps the pixel, 0 clears it.
pub fn matte(model: &Path, img: &RgbaImage) -> Result<GrayImage> {
    let (plan, size) = load(model)?;
    let small = imageops::resize(img, size as u32, size as u32, FilterType::Triangle);
    // ImageNet normalisation, as the U²-Net family was trained.
    let (mean, std) = ([0.485f32, 0.456, 0.406], [0.229f32, 0.224, 0.225]);
    let input: Tensor = tract_ndarray::Array4::from_shape_fn((1, 3, size, size), |(_, c, y, x)| {
        (small.get_pixel(x as u32, y as u32)[c] as f32 / 255.0 - mean[c]) / std[c]
    })
    .into();
    let out = plan
        .run(tvec!(input.into()))
        .map_err(|e| Error::internal(format!("background model failed: {e}")))?;
    let pred =
        out[0].to_plain_array_view::<f32>().map_err(|e| Error::internal(format!("model output: {e}")))?;
    let flat: Vec<f32> = pred.iter().copied().collect();
    if flat.len() < size * size {
        return Err(Error::internal("background model gave a mask of the wrong size"));
    }
    let (lo, hi) = flat.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    let span = (hi - lo).max(1e-6);
    let mask = GrayImage::from_fn(size as u32, size as u32, |x, y| {
        image::Luma([(((flat[y as usize * size + x as usize] - lo) / span) * 255.0) as u8])
    });
    Ok(imageops::resize(&mask, img.width(), img.height(), FilterType::Triangle))
}
