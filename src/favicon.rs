use std::{cell::OnceCell, io::Cursor};

use base64::{Engine, engine::general_purpose::STANDARD};
use data_url::DataUrl;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};

const SIDE: u32 = 32;

#[derive(Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Favicon {
    pub png: String,
    #[serde(skip)]
    texture: OnceCell<Option<TextureHandle>>,
}

impl Favicon {
    pub fn from_png(png: String) -> Self {
        Self {
            png,
            texture: OnceCell::new(),
        }
    }

    pub fn from_data_url(value: &str) -> Option<Self> {
        if value.len() > 512 * 1024 {
            return None;
        }

        let (bytes, _) = DataUrl::process(value).ok()?.decode_to_vec().ok()?;
        let image = raster(&bytes).or_else(|| svg(&bytes))?;

        Self::encode(image)
    }

    pub fn from_tab(image: ColorImage) -> Option<Self> {
        let [w, h] = image.resolution();
        let pixels = image
            .pixels()
            .iter()
            .flat_map(|c| c.to_srgba_unmultiplied())
            .collect();
        let rgba = RgbaImage::from_raw(w as u32, h as u32, pixels)?;

        Self::encode(rgba.into())
    }

    fn encode(mut image: DynamicImage) -> Option<Self> {
        if image.width() > SIDE || image.height() > SIDE {
            image = image.thumbnail(SIDE, SIDE);
        }

        let rgba = image.into_rgba8();
        if rgba.pixels().all(|p| p[3] == 0) {
            return None;
        }

        let mut png = Cursor::new(Vec::new());
        rgba.write_to(&mut png, ImageFormat::Png).ok()?;

        Some(Self::from_png(STANDARD.encode(png.into_inner())))
    }

    pub fn texture(&self, ctx: &Context) -> Option<&TextureHandle> {
        self.texture
            .get_or_init(|| {
                let bytes = STANDARD.decode(&self.png).ok()?;
                let image = raster(&bytes)?.into_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                let pixels = ColorImage::from_rgba_unmultiplied(size, &image);

                Some(ctx.load_texture("favicon", pixels, TextureOptions::LINEAR))
            })
            .as_ref()
    }
}

fn raster(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);

    reader.decode().ok()
}

fn svg(bytes: &[u8]) -> Option<DynamicImage> {
    // usvg doesn't match the CSS :root selector.
    let source = std::str::from_utf8(bytes).ok()?.replace(":root", "svg");

    // Imported SVGs must not resolve files or nested images.
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_str(&source, &usvg::Options::default(), &resolvers).ok()?;
    let size = tree.size();
    let scale = SIDE as f32 / size.width().max(size.height());
    let offset = |v| (SIDE as f32 - v * scale) / 2.;
    let transform = tiny_skia::Transform::from_scale(scale, scale)
        .post_translate(offset(size.width()), offset(size.height()));
    let mut pixmap = tiny_skia::Pixmap::new(SIDE, SIDE)?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    Some(RgbaImage::from_raw(SIDE, SIDE, pixmap.take_demultiplied())?.into())
}
