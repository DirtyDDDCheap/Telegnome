//! Pictures as plain memory, which may go to other threads, unlike the types of GTK and cairo.

use std::path::Path;

use relm4::gtk::cairo::{Context, Format, ImageSurface};
use relm4::gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};

/// Bytes of one pixel.
pub const PIXEL: usize = 4;

/// Premultiplied, blue first, no gaps between the rows: what cairo and GTK both take.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Pixels {
    /// Upright. `most` limits the longer side.
    pub fn read(path: &Path, most: Option<f64>) -> Option<Self> {
        Self::open(path, most).map(|(picture, _)| picture)
    }

    /// With the size it has in the file.
    pub fn open(path: &Path, most: Option<f64>) -> Option<(Self, (f64, f64))> {
        let picture = Pixbuf::from_file(path).ok()?;
        let picture = picture.apply_embedded_orientation().unwrap_or(picture);
        let size = (f64::from(picture.width()), f64::from(picture.height()));
        let scale = most.map_or(1.0, |most| (most / size.0.max(size.1)).min(1.0));
        if scale == 1.0 {
            return Some((Self::of(&picture), size));
        }
        let side = |side: f64| ((side * scale).round() as i32).max(1);
        let small = picture.scale_simple(side(size.0), side(size.1), InterpType::Bilinear)?;
        Some((Self::of(&small), size))
    }

    pub fn of(picture: &Pixbuf) -> Self {
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let (stride, channels) = (picture.rowstride() as usize, picture.n_channels() as usize);
        let bytes = picture.read_pixel_bytes();
        let mut data = Vec::with_capacity(width * height * PIXEL);
        for row in bytes.chunks(stride).take(height) {
            for pixel in row.chunks_exact(channels).take(width) {
                let alpha = pixel.get(3).copied().unwrap_or(255);
                let part = |color: u8| (u16::from(color) * u16::from(alpha) + 127) / 255;
                data.extend([
                    part(pixel[2]) as u8,
                    part(pixel[1]) as u8,
                    part(pixel[0]) as u8,
                ]);
                data.push(alpha);
            }
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn of_texture(texture: &gdk::Texture) -> Self {
        let (width, height) = (texture.width() as usize, texture.height() as usize);
        let mut data = vec![0; width * height * PIXEL];
        // GTK gives the format of cairo.
        texture.download(&mut data, width * PIXEL);
        Self {
            width,
            height,
            data,
        }
    }

    pub fn of_surface(mut surface: ImageSurface) -> Option<Self> {
        let (width, height) = (surface.width() as usize, surface.height() as usize);
        let stride = surface.stride() as usize;
        surface.flush();
        let bytes = surface.data().ok()?;
        let rows = bytes.chunks(stride).take(height);
        let data = rows
            .flat_map(|row| &row[..width * PIXEL])
            .copied()
            .collect();
        Some(Self {
            width,
            height,
            data,
        })
    }

    /// A copy of a surface that is still in use.
    pub fn of_shared(surface: &ImageSurface) -> Option<Self> {
        let copy = ImageSurface::create(Format::ARgb32, surface.width(), surface.height()).ok()?;
        let cr = Context::new(&copy).ok()?;
        cr.set_source_surface(surface, 0.0, 0.0).ok()?;
        cr.paint().ok()?;
        drop(cr);
        Self::of_surface(copy)
    }

    pub fn surface(&self) -> Option<ImageSurface> {
        self.clone().into_surface()
    }

    pub fn into_surface(self) -> Option<ImageSurface> {
        let (width, height) = (self.width as i32, self.height as i32);
        let stride = (self.width * PIXEL) as i32;
        ImageSurface::create_for_data(self.data, Format::ARgb32, width, height, stride).ok()
    }

    pub fn texture(&self) -> gdk::Texture {
        gdk::MemoryTexture::new(
            self.width as i32,
            self.height as i32,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &glib::Bytes::from(&self.data),
            self.width * PIXEL,
        )
        .upcast()
    }

    pub fn is_opaque(&self) -> bool {
        self.data
            .as_chunks::<PIXEL>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255)
    }

    /// The color at a point, clamped to the picture.
    pub fn color_at(&self, x: f64, y: f64) -> gdk::RGBA {
        let pixel = self.pixel(x, y);
        let alpha = f32::from(pixel[3].max(1));
        let part = |byte: u8| (f32::from(byte) / alpha).min(1.0);
        gdk::RGBA::new(part(pixel[2]), part(pixel[1]), part(pixel[0]), 1.0)
    }

    pub fn alpha_at(&self, x: f64, y: f64) -> f32 {
        f32::from(self.pixel(x, y)[3]) / 255.0
    }

    fn pixel(&self, x: f64, y: f64) -> &[u8] {
        let x = (x.max(0.0) as usize).min(self.width - 1);
        let y = (y.max(0.0) as usize).min(self.height - 1);
        let start = (y * self.width + x) * PIXEL;
        &self.data[start..start + PIXEL]
    }

    pub fn into_pixbuf(self) -> Option<Pixbuf> {
        let is_opaque = self.is_opaque();
        let channels = if is_opaque { 3 } else { 4 };
        let mut data = Vec::with_capacity(self.width * self.height * channels);
        for pixel in self.data.as_chunks::<PIXEL>().0 {
            let alpha = u16::from(pixel[3]);
            let part = |byte: u8| match alpha {
                0 => 0,
                255 => byte,
                _ => ((u16::from(byte) * 255 + alpha / 2) / alpha).min(255) as u8,
            };
            data.extend([part(pixel[2]), part(pixel[1]), part(pixel[0])]);
            if !is_opaque {
                data.push(pixel[3]);
            }
        }
        Some(Pixbuf::from_bytes(
            &glib::Bytes::from_owned(data),
            Colorspace::Rgb,
            !is_opaque,
            8,
            self.width as i32,
            self.height as i32,
            (self.width * channels) as i32,
        ))
    }
}
