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
    /// Width and height in px of the box `draw` clips to; a block has one (`GL-80`).
    clip: Option<(f32, f32)>,
}

type ShapeKey = (String, u32, u16, u32, usize, u8);

struct Run {
    glyphs: Vec<PGlyph>,
    width: f32,
    lines: usize,
    /// How far the glyphs really reach, which the hinted advances can push past `width`.
    extent: f32,
}

/// How a block treats the line breaks of its source (`GL-80`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    /// Every run of whitespace, newlines included, is one space: one paragraph.
    Flat = 0,
    /// A newline ends a line, a run of blank lines is one small gap.
    Paragraphs = 1,
}

const MAX_CHARS: usize = 2000;

/// The text of a block as groups: `Some(line)` is text, `None` is one gap. Control
/// characters go, runs of white space are one space, the length is bounded.
pub fn normalise(text: &str, flow: Flow) -> Vec<Option<String>> {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .take(MAX_CHARS)
        .collect();
    let squash = |l: &str| l.split_whitespace().collect::<Vec<_>>().join(" ");
    match flow {
        Flow::Flat => {
            let one = squash(&clean);
            if one.is_empty() {
                vec![]
            } else {
                vec![Some(one)]
            }
        }
        Flow::Paragraphs => {
            let mut out: Vec<Option<String>> = Vec::new();
            for l in clean.lines() {
                let l = squash(l);
                if l.is_empty() {
                    if matches!(out.last(), Some(Some(_))) {
                        out.push(None);
                    }
                } else {
                    out.push(Some(l));
                }
            }
            while matches!(out.last(), Some(None)) {
                out.pop();
            }
            out
        }
    }
}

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
    /// ellipsis where it is cut. `weight` is 400, 700 or 800. With `lines` of 2 or more and a
    /// width it is a block (`shape_block`): paragraphs stack against one line budget and
    /// the result is clipped to its box when drawn (`GL-80`).
    pub fn shape(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
    ) -> Rc<Shaped> {
        if lines >= 2 && max_w.is_some() {
            return self.shape_block(text, px, weight, max_w, lines, Flow::Paragraphs);
        }
        self.shape_cached(text, px, weight, max_w, lines, Flow::Flat, false)
    }

    /// A text block (`GL-80`): normalised, wrapped to `max_w`, at most `lines` lines in all,
    /// an ellipsis on the last visible line when more follows, and a clip box that `draw`
    /// applies, so no glyph can leave the box whatever the content.
    pub fn shape_block(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
        flow: Flow,
    ) -> Rc<Shaped> {
        self.shape_cached(text, px, weight, max_w, lines.max(1), flow, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_cached(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
        flow: Flow,
        block: bool,
    ) -> Rc<Shaped> {
        let key: ShapeKey = (
            text.to_owned(),
            px.to_bits(),
            weight,
            max_w.map_or(0, |w| w.round() as u32 + 1),
            lines,
            flow as u8 + 2 * block as u8,
        );
        if let Some(s) = self.cache.get(&key) {
            return s.clone();
        }
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        let shaped = Rc::new(if block {
            self.block(text, px, weight, max_w, lines, flow)
        } else {
            let one = self.run(text, px, weight, max_w, lines, Wrap::Word);
            Shaped {
                glyphs: one.glyphs,
                width: one.width,
                height: one.lines as f32 * (px * 1.25).round(),
                lines: one.lines,
                clip: None,
            }
        });
        self.cache.insert(key, shaped.clone());
        shaped
    }

    fn block(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
        flow: Flow,
    ) -> Shaped {
        let line_h = (px * 1.25).round();
        let groups = normalise(text, flow);
        let gap = (px * 0.5).round();
        let mut glyphs = Vec::new();
        let (mut width, mut used, mut y_off) = (0.0f32, 0usize, 0.0f32);
        let mut pending_gap = false;
        let mut i = 0;
        while i < groups.len() && used < lines {
            let Some(g) = &groups[i] else {
                pending_gap = true;
                i += 1;
                continue;
            };
            let more = groups[i + 1..].iter().any(|g| g.is_some());
            let room = lines - used;
            let free = self.run(g, px, weight, max_w, usize::MAX / 2, Wrap::WordOrGlyph);
            let cut = free.lines > room || (free.lines == room && more);
            let mut one = if cut && free.lines <= room {
                // It fills the last line exactly and more follows: end it with an ellipsis.
                let tail = format!("{}\u{2026}", g.trim_end());
                self.run(&tail, px, weight, max_w, room, Wrap::WordOrGlyph)
            } else {
                self.run(g, px, weight, max_w, room, Wrap::WordOrGlyph)
            };
            if pending_gap && used > 0 && y_off < 2.0 * gap {
                y_off += gap;
            }
            pending_gap = false;
            let dy = (y_off + used as f32 * line_h).round() as i32;
            for pg in one.glyphs.drain(..) {
                glyphs.push(PGlyph { y: pg.y + dy, ..pg });
            }
            width = width.max(one.width);
            used += one.lines;
            if cut {
                break;
            }
            i += 1;
        }
        let height = used as f32 * line_h + y_off;
        let clip_w = max_w.unwrap_or(width.max(1.0));
        Shaped {
            glyphs,
            width,
            height,
            lines: used,
            clip: Some((clip_w, height)),
        }
    }

    /// `run_at` with the wrap width lowered until the drawn glyphs fit `max_w`: hinted advances
    /// are wider than the measure the line breaks use, and a line must not be cut mid-word by
    /// its box (`GL-80`).
    fn run(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
        wrap: Wrap,
    ) -> Run {
        let mut eff = max_w;
        let mut r = self.run_at(text, px, weight, eff, lines, wrap);
        if let Some(w) = max_w {
            for _ in 0..4 {
                if r.extent <= w + 0.5 {
                    break;
                }
                eff = Some(eff.unwrap_or(w) * w / r.extent - 1.0);
                r = self.run_at(text, px, weight, eff, lines, wrap);
            }
        }
        r
    }

    fn run_at(
        &mut self,
        text: &str,
        px: f32,
        weight: u16,
        max_w: Option<f32>,
        lines: usize,
        wrap: Wrap,
    ) -> Run {
        let line_h = (px * 1.25).round();
        let mut buf = Buffer::new(&mut self.fs, Metrics::new(px, line_h));
        buf.set_hinting(Hinting::Enabled);
        buf.set_wrap(wrap);
        buf.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(lines.max(1))));
        buf.set_size(max_w, None);
        let attrs = Attrs::new()
            .family(Family::Name("Inter Variable"))
            .weight(Weight(weight));
        buf.set_text(text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.fs, false);
        let mut glyphs = Vec::new();
        let (mut width, mut n, mut extent) = (0.0f32, 0usize, 0.0f32);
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
                extent = extent.max(g.x - lead + g.w);
                let p = g.physical((-lead, run.line_y), 1.0);
                glyphs.push(PGlyph {
                    key: p.cache_key,
                    x: p.x,
                    y: p.y,
                });
            }
        }
        Run {
            glyphs,
            width,
            lines: n,
            extent,
        }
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
        let k = gfx.scale();
        if let Some((cw, ch)) = s.clip {
            // A little room at the sides for the overhang of a hinted glyph.
            gfx.push_clip(Rect::new(x - 2.0 / k, y, (cw + 4.0) / k, ch / k));
        }
        self.draw_glyphs(gfx, s, x, y, color);
        if s.clip.is_some() {
            gfx.pop_clip();
        }
    }

    fn draw_glyphs(&mut self, gfx: &mut Gfx, s: &Shaped, x: f32, y: f32, color: Color) {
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

    const CHAPTERS: &str = "ACTION BUTTON PICTURES PRESENTS LOS ANGELES NOIRE\n\n\"Boy that steak has seen better days.\"\n\n. . . And we can commit disrespect in our griefs!\n\n00:00:00 - Overture\n00:03:23 - Introduction\n02:44:14 - Episode #7\n02:59:08 - Episode #8\n03:22:55 - Episode #9\n03:39:08 - Episode #10\n";

    fn block(text: &str, lines: usize, flow: Flow) -> Rc<Shaped> {
        Text::new(256).shape_block(text, 20.0, 400, Some(500.0), lines, flow)
    }

    fn inside(s: &Shaped, lines: usize) {
        let (cw, ch) = s.clip.expect("a block has a clip box");
        assert!(s.lines <= lines, "{} lines of {lines}", s.lines);
        assert!(s.width <= 500.5, "width {}", s.width);
        assert!(s.height <= ch + 0.01 && s.height <= lines as f32 * 25.0 + 20.0);
        assert!((cw - 500.0).abs() < 0.01);
        for g in &s.glyphs {
            assert!(
                g.y as f32 <= s.height,
                "glyph at {} under {}",
                g.y,
                s.height
            );
        }
    }

    #[test]
    fn a_chapter_list_is_a_flat_two_line_hero_with_an_ellipsis() {
        let s = block(CHAPTERS, 2, Flow::Flat);
        inside(&s, 2);
        assert_eq!(s.lines, 2);
        let all = Text::new(256).shape_block(CHAPTERS, 20.0, 400, Some(500.0), 20, Flow::Flat);
        assert!(all.lines > 2 && s.glyphs.len() < all.glyphs.len());
    }

    #[test]
    fn paragraphs_share_one_line_budget() {
        let s = block(CHAPTERS, 4, Flow::Paragraphs);
        inside(&s, 4);
        assert_eq!(s.lines, 4, "the budget is used up, not once a paragraph");
        let many = "line\n".repeat(50);
        assert_eq!(block(&many, 4, Flow::Paragraphs).lines, 4);
    }

    #[test]
    fn a_gap_is_one_gap_however_many_blank_lines() {
        let a = block("one\n\n\n\n\n\ntwo", 4, Flow::Paragraphs);
        let b = block("one\n\ntwo", 4, Flow::Paragraphs);
        assert_eq!(a.height, b.height);
        assert_eq!(a.lines, 2);
        let flat = block("one\n\n\n\ntwo", 4, Flow::Flat);
        assert_eq!(flat.lines, 1, "flat folds the breaks into spaces");
    }

    #[test]
    fn short_text_is_not_cut() {
        let s = block("A short line.", 2, Flow::Flat);
        let one = Text::new(256).shape("A short line.", 20.0, 400, None, 1);
        assert_eq!(s.lines, 1);
        assert_eq!(s.glyphs.len(), one.glyphs.len());
    }

    #[test]
    fn a_text_that_fills_the_last_line_exactly_ends_with_an_ellipsis_when_more_follows() {
        let with_more = block("alpha\nbeta\ngamma", 2, Flow::Paragraphs);
        let without = block("alpha\nbeta", 2, Flow::Paragraphs);
        assert_eq!(with_more.lines, 2);
        assert_eq!(with_more.glyphs.len(), without.glyphs.len() + 1);
    }

    #[test]
    fn a_long_unbroken_word_or_url_breaks_inside_the_width() {
        let word = "x".repeat(400);
        inside(&block(&word, 2, Flow::Flat), 2);
        let url = format!("https://example.com/{}", "a/b?c=d&".repeat(60));
        inside(&block(&url, 3, Flow::Paragraphs), 3);
    }

    #[test]
    fn emoji_right_to_left_and_ten_thousand_characters_stay_inside() {
        inside(&block(&"\u{1F600}".repeat(500), 2, Flow::Flat), 2);
        inside(
            &block(
                &"\u{05E9}\u{05DC}\u{05D5}\u{05DD} \u{0645}\u{0631}\u{062D}\u{0628}\u{0627} "
                    .repeat(300),
                2,
                Flow::Flat,
            ),
            2,
        );
        inside(&block(&"word ".repeat(2000), 2, Flow::Flat), 2);
        inside(
            &block(&"line of text\n\n".repeat(700), 4, Flow::Paragraphs),
            4,
        );
    }

    #[test]
    fn empty_and_blank_text_is_an_empty_block() {
        for t in ["", "   ", "\n\n\n", "\t \n"] {
            let s = block(t, 2, Flow::Paragraphs);
            assert_eq!((s.lines, s.glyphs.len(), s.height), (0, 0, 0.0));
        }
    }

    #[test]
    fn normalising_drops_controls_and_bounds_the_length() {
        let g = normalise("a\u{0}b\u{7}  c\r\n\r\nd", Flow::Paragraphs);
        assert_eq!(
            g,
            vec![Some("ab c".to_string()), None, Some("d".to_string())]
        );
        let long = normalise(&"y".repeat(10_000), Flow::Flat);
        assert_eq!(long[0].as_ref().unwrap().len(), MAX_CHARS);
    }

    #[test]
    fn plain_shape_with_lines_is_a_block() {
        let s = Text::new(256).shape(CHAPTERS, 20.0, 400, Some(500.0), 3);
        inside(&s, 3);
    }
}

#[cfg(test)]
mod wrap_inside {
    use super::*;

    #[test]
    fn wrapped_lines_are_drawn_inside_the_box_whatever_the_hinting() {
        let para = "A long paragraph of the biography of Cast Member 29. She is known for many roles, and this is a few sentences of her life so the page has text to show. ".repeat(3);
        for w in [952.0f32, 700.0, 500.0, 333.0, 211.0] {
            for lines in [1usize, 2, 6, 100] {
                let mut t = Text::new(256);
                let r = t.run(&para, 20.0, 400, Some(w), lines, Wrap::WordOrGlyph);
                assert!(r.extent <= w + 0.5, "w {w} lines {lines}: {}", r.extent);
                assert!(r.glyphs.iter().all(|g| (g.x as f32) < w), "w {w}");
            }
        }
    }

    #[test]
    fn a_line_limit_that_is_not_reached_changes_nothing() {
        let para = "A long paragraph of the biography of Cast Member 29. She is known for many roles, and this is a few sentences of her life so the page has text to show. ".repeat(3);
        let mut t = Text::new(256);
        let free = t.run(&para, 20.0, 400, Some(952.0), 100, Wrap::WordOrGlyph);
        let lim = t.run(&para, 20.0, 400, Some(952.0), 6, Wrap::WordOrGlyph);
        assert_eq!(free.lines, lim.lines);
        let pos = |r: &Run| r.glyphs.iter().map(|g| (g.x, g.y)).collect::<Vec<_>>();
        let maxx = |r: &Run| r.glyphs.iter().map(|g| g.x).max().unwrap();
        assert!(maxx(&free) < 952);
        assert!(maxx(&lim) < 952, "limited {}", maxx(&lim));
        assert_eq!(pos(&free), pos(&lim));
    }
}
