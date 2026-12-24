//! Lecture des PDF : rendu des pages en image et extraction du texte.

use std::fs;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::{Affine, BezPath, Point, Rect, Vec2};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use image::RgbImage;

/// Unités d'un glyphe pour une taille de police de 1.
const UNITS_PER_EM: f64 = 1000.0;

pub struct Document(Pdf);

/// Mémoire de rendu réutilisée d'une page à l'autre par un même thread.
pub type Cache<'a> = RenderCache<'a>;

impl Document {
    pub fn open(path: &Path) -> io::Result<Self> {
        let pdf = guarded(|| {
            Pdf::new(fs::read(path)?).map_err(|error| {
                io::Error::other(match error {
                    LoadPdfError::Decryption(DecryptionError::PasswordProtected) => {
                        "PDF protégé par un mot de passe"
                    }
                    LoadPdfError::Decryption(_) => "chiffrement du PDF non pris en charge",
                    LoadPdfError::Invalid => "PDF invalide",
                })
            })
        })?;
        if pdf.pages().is_empty() {
            return Err(io::Error::other("PDF sans page lisible"));
        }
        Ok(Document(pdf))
    }

    pub fn pages(&self) -> usize {
        self.0.pages().len()
    }

    /// Nombre de pixels de la plus grande page.
    pub fn largest_page(&self, dpi: u32) -> u64 {
        let pixels = |page: &Page| {
            let (width, height) = page_size(page, dpi);
            u64::from(width) * u64::from(height)
        };
        self.0.pages().iter().map(pixels).max().unwrap_or(0)
    }

    /// Dessine une page sur fond blanc.
    pub fn render<'a>(&'a self, index: usize, dpi: u32, cache: &Cache<'a>) -> io::Result<RgbImage> {
        let page = &self.0.pages()[index];
        let (width, height) = page_size(page, dpi);
        if width.max(height) > u32::from(u16::MAX) {
            return Err(io::Error::other("page trop grande pour cette résolution"));
        }
        let (natural_width, natural_height) = page.render_dimensions();
        guarded(|| {
            // L'arrondi se fait vers le bas : viser le milieu du dernier pixel.
            let settings = PixmapSettings {
                x_scale: (width as f32 + 0.01) / natural_width,
                y_scale: (height as f32 + 0.01) / natural_height,
                bg_color: WHITE,
            };
            let pixmap = hayro::render(
                page,
                cache,
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &settings,
            );
            let (width, height) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
            let pixels = pixmap
                .data_as_u8_slice()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect();
            RgbImage::from_raw(width, height, pixels)
                .ok_or_else(|| io::Error::other("rendu impossible"))
        })
    }

    /// Texte contenu dans une page, dans l'ordre du document, y compris le
    /// texte invisible qu'un scanner ajoute derrière l'image.
    pub fn text(&self, index: usize) -> io::Result<String> {
        let page = &self.0.pages()[index];
        guarded(|| {
            let cache = InterpreterCache::new();
            let mut context = Context::new(
                Affine::IDENTITY,
                Rect::new(0.0, 0.0, 1.0, 1.0),
                &cache,
                page.xref(),
                InterpreterSettings::default(),
            );
            let mut text = Text::default();
            interpret_page(page, &mut context, &mut text);
            let lines: Vec<&str> = text.content.lines().map(str::trim_end).collect();
            Ok(lines.join("\n").trim().to_string())
        })
    }
}

fn page_size(page: &Page, dpi: u32) -> (u32, u32) {
    let (width, height) = page.render_dimensions();
    let pixels = |points: f32| ((points * dpi as f32 / 72.0 - 0.001).ceil() as u32).max(1);
    (pixels(width), pixels(height))
}

/// Un PDF très abîmé peut faire échouer la bibliothèque : le lot continue.
fn guarded<T>(work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    catch_unwind(AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(io::Error::other("PDF illisible (erreur interne)")))
}

/// Fin du dernier caractère écrit, pour retrouver les espaces et les lignes.
struct Pen {
    end: Point,
    direction: Vec2,
    size: f64,
}

#[derive(Default)]
struct Text {
    content: String,
    pen: Option<Pen>,
}

impl Text {
    fn push(&mut self, glyph: &Glyph, transform: Affine, vertical: bool) {
        let start = transform * Point::ZERO;
        let vector = |x: f64, y: f64| transform * Point::new(x, y) - start;
        let (advance, direction) = if vertical {
            (vector(0.0, -UNITS_PER_EM), vector(0.0, -1.0))
        } else {
            let width = match glyph {
                Glyph::Outline(glyph) => glyph.advance_width(),
                Glyph::Type3(glyph) => glyph.advance_width(),
            };
            (
                vector(f64::from(width.unwrap_or(500.0)), 0.0),
                vector(1.0, 0.0),
            )
        };
        if direction.hypot() == 0.0 {
            return;
        }
        let direction = direction.normalize();
        let size = vector(0.0, UNITS_PER_EM).hypot();
        let text = match glyph.as_unicode() {
            Some(BfString::Char(character)) => character.to_string(),
            Some(BfString::String(text)) => text,
            None => char::REPLACEMENT_CHARACTER.to_string(),
        };
        if let Some(pen) = &self.pen {
            let gap = start - pen.end;
            let em = size.max(pen.size);
            let along = gap.dot(pen.direction);
            let new_line = gap.cross(pen.direction).abs() > 0.6 * em
                || along < -em
                || direction.dot(pen.direction) < 0.9;
            if new_line {
                self.content.push('\n');
            } else if along > 0.15 * em
                && !self.content.ends_with(char::is_whitespace)
                && !text.starts_with(char::is_whitespace)
            {
                self.content.push(' ');
            }
        }
        self.content
            .extend(text.chars().filter(|character| !character.is_control()));
        self.pen = Some(Pen {
            end: start + advance,
            direction,
            size,
        });
    }
}

impl Device<'_> for Text {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        let vertical = matches!(run.writing_mode(), WritingMode::Vertical);
        for glyph in run.glyphs() {
            self.push(glyph, props.transform * glyph.transform(), vertical);
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
