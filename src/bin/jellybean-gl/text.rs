//! Text (`GL-3`): cosmic-text shapes and lays out, swash rasterises each glyph once into an
//! atlas, and the renderer draws quads. No system fonts: Inter is bundled.

use crate::gfx::{Color, Gfx, Rect};
use cosmic_text::{
    Attrs, Buffer, CacheKey, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Hinting, Metrics,
    Shaping, SwashCache, SwashContent, Weight, Wrap, fontdb,
};
use std::collections::HashMap;
use std::rc::Rc;

pub const FONT: &[u8] = include_bytes!("../../../tools/steam-art/fonts/InterVariable.ttf");

#[derive(Clone, Copy)]
struct Slot {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    left: i32,
    top: i32,
}

struct PGlyph {
    key: CacheKey,
    x: i32,
    y: i32,
}

/// Shaped text in physical px: glyph positions are relative to the top-left of the box.
pub struct Shaped {
    glyphs: Vec<PGlyph>,
    pub width: f32,
    pub height: f32,
    #[cfg_attr(not(test), allow(dead_code))]
    pub lines: usize,
}

type ShapeKey = (String, u32, u16, u32, usize);

pub struct Text {
    fs: FontSystem,
    swash: SwashCache,
    slots: HashMap<CacheKey, Option<Slot>>,
    cache: HashMap<ShapeKey, Rc<Shaped>>,
    size: i32,
    cx: i32,
    cy: i32,
    row_h: i32,
    pub full: bool,
}

impl Text {
    pub fn new(atlas_size: i32) -> Self {
        let mut db = fontdb::Database::new();
        db.load_font_data(FONT.to_vec());
        db.set_sans_serif_family("Inter Variable");
        let fs = FontSystem::new_with_locale_and_db("en-US".into(), db);
        Self {
            fs,
            swash: SwashCache::new(),
            slots: HashMap::new(),
            cache: HashMap::new(),
            size: atlas_size,
            cx: 1,
            cy: 1,
            row_h: 0,
            full: false,
        }
    }

    #[cfg(test)]
    pub fn family_name(&self) -> String {
        self.fs
            .db()
            .faces()
            .next()
            .map(|f| {
                f.families
                    .first()
                    .map(|(n, _)| n.clone())
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    }

    /// Shapes `text` at `px` physical px, at most `lines` lines of `max_w` px, with an
    /// ellipsis where it is cut. `weight` is 400, 700 or 800.
    pub fn shape(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
    ) -> Rc<Shaped> {
        let key: ShapeKey = (
            text.to_owned(),
            px.to_bits(),
            weight,
            max_w.map_or(0, |w| w.round() as u32 + 1),
            lines,
        );
        if let Some(s) = self.cache.get(&key) {
            return s.clone();
        }
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        let line_h = (px * 1.25).round();
        let mut buf = Buffer::new(&mut self.fs, Metrics::new(px, line_h));
        buf.set_hinting(Hinting::Enabled);
        buf.set_wrap(Wrap::Word);
        buf.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(lines.max(1))));
        buf.set_size(max_w, None);
        let attrs = Attrs::new()
            .family(Family::Name("Inter Variable"))
            .weight(Weight(weight));
        buf.set_text(text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.fs, false);
        let mut glyphs = Vec::new();
        let (mut width, mut n) = (0.0f32, 0usize);
        for run in buf.layout_runs() {
            n += 1;
            width = width.max(run.line_w);
            // A wrapped line can start with the space the break fell on.
            let lead = run
                .glyphs
                .iter()
                .find(|g| !run.text[g.start..g.end].trim().is_empty())
                .map_or(0.0, |g| g.x);
            for g in run.glyphs {
                if g.x < lead {
                    continue;
                }
                let p = g.physical((-lead, run.line_y), 1.0);
                glyphs.push(PGlyph {
                    key: p.cache_key,
                    x: p.x,
                    y: p.y,
                });
            }
        }
        let shaped = Rc::new(Shaped {
            glyphs,
            width,
            height: n as f32 * line_h,
            lines: n,
        });
        self.cache.insert(key, shaped.clone());
        shaped
    }

    fn slot(&mut self, gfx: &Gfx, key: CacheKey) -> Option<Slot> {
        if let Some(s) = self.slots.get(&key) {
            return *s;
        }
        let img = self.swash.get_image_uncached(&mut self.fs, key);
        let slot = img.and_then(|img| {
            if img.content != SwashContent::Mask || img.placement.width == 0 {
                return None;
            }
            let (w, h) = (img.placement.width as i32, img.placement.height as i32);
            if self.cx + w + 1 > self.size {
                self.cx = 1;
                self.cy += self.row_h + 1;
                self.row_h = 0;
            }
            if self.cy + h + 1 > self.size {
                self.full = true;
                return None;
            }
            let s = Slot {
                x: self.cx,
                y: self.cy,
                w,
                h,
                left: img.placement.left,
                top: img.placement.top,
            };
            self.cx += w + 1;
            self.row_h = self.row_h.max(h);
            gfx.upload_glyph(s.x, s.y, w, h, &img.data);
            Some(s)
        });
        self.slots.insert(key, slot);
        slot
    }

    /// Draws shaped text with its top-left at (`x`, `y`) of the current space. The origin is
    /// put on a whole pixel so glyphs keep the grid they were hinted for.
    pub fn draw(&mut self, gfx: &mut Gfx, s: &Shaped, x: f32, y: f32, color: Color) {
        let (sx, sy) = gfx.to_screen(x, y);
        let k = gfx.scale();
        let (ox, oy) = (sx.round(), sy.round());
        for g in &s.glyphs {
            let Some(slot) = self.slot(gfx, g.key) else {
                continue;
            };
            let dx = ox + (g.x + slot.left) as f32 * k;
            let dy = oy + (g.y - slot.top) as f32 * k;
            // The renderer maps through the transform again, so give it space coordinates.
            let (lx, ly) = (
                (dx - gfx.to_screen(0.0, 0.0).0) / k,
                (dy - gfx.to_screen(0.0, 0.0).1) / k,
            );
            gfx.glyph(
                Rect::new(lx, ly, slot.w as f32, slot.h as f32),
                Rect::new(slot.x as f32, slot.y as f32, slot.w as f32, slot.h as f32),
                color,
            );
        }
    }

    pub fn glyphs_cached(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_font_is_found_by_name() {
        let t = Text::new(256);
        assert_eq!(t.family_name(), "Inter Variable");
    }

    #[test]
    fn a_long_title_is_cut_with_an_ellipsis_inside_its_width() {
        let mut t = Text::new(256);
        let title = "A very long title that cannot possibly fit on a single line of a card";
        let free = t.shape(title, 20.0, 700, None, 1);
        let cut = t.shape(title, 20.0, 700, Some(156.0), 1);
        assert!(free.width > 400.0);
        assert!(cut.width <= 156.5, "{}", cut.width);
        assert_eq!(cut.lines, 1);
        assert!(cut.glyphs.len() < free.glyphs.len(), "the end is gone");
        let short = t.shape("Alien", 20.0, 700, Some(156.0), 1);
        let alone = t.shape("Alien", 20.0, 700, None, 1);
        assert_eq!(
            short.glyphs.len(),
            alone.glyphs.len(),
            "a title that fits is not cut"
        );
    }

    #[test]
    fn an_overview_wraps_to_two_lines_and_stops() {
        let mut t = Text::new(256);
        let long = "word ".repeat(200);
        let s = t.shape(&long, 20.0, 400, Some(500.0), 2);
        assert_eq!(s.lines, 2);
        assert!(s.width <= 500.5);
    }

    #[test]
    fn the_shaper_kerns_pairs() {
        let mut t = Text::new(256);
        let pair = t.shape("AV", 40.0, 400, None, 1).width;
        let apart = t.shape("A", 40.0, 400, None, 1).width + t.shape("V", 40.0, 400, None, 1).width;
        assert!(pair < apart - 0.5, "AV {pair} against A+V {apart}");
    }

    #[test]
    fn weights_change_the_width() {
        let mut t = Text::new(256);
        let regular = t.shape("Continue Watching", 26.0, 400, None, 1).width;
        let heavy = t.shape("Continue Watching", 26.0, 800, None, 1).width;
        assert!(heavy > regular + 1.0, "{heavy} against {regular}");
    }
}
