//! The renderer (`GL-2`): a list of draw commands built each frame, batched by texture and
//! clip rectangle, drawn with one shader. Shapes are signed-distance fields, so rounded
//! corners, borders, glows and gradients cost no geometry.

use glow::HasContext;

pub type Color = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn inflate(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect::new(x, y, (r - x).max(0.0), (b - y).max(0.0))
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

const FLOATS: usize = 20;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Rect = 0,
    Glow = 1,
    Image = 2,
    GradV = 3,
    GradH = 4,
    Glyph = 5,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BatchKey {
    tex: Option<glow::Texture>,
    clip: Option<[i32; 4]>,
}

struct Batch {
    key: BatchKey,
    start: usize,
    count: usize,
}

/// A scale then a translation: what the focused card's 1.04 and a scrolled list need.
#[derive(Clone, Copy)]
struct Xf {
    s: f32,
    tx: f32,
    ty: f32,
}

pub struct Gfx {
    pub gl: glow::Context,
    prog: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    verts: Vec<f32>,
    batches: Vec<Batch>,
    xf: Vec<Xf>,
    clips: Vec<Rect>,
    pub atlas: glow::Texture,
    pub atlas_size: i32,
    width: i32,
    height: i32,
    /// Draw calls and vertices of the last frame, for the log.
    pub last_calls: usize,
    pub last_quads: usize,
}

const VERT: &str = r#"#version 330 core
layout(location=0) in vec2 a_pos;
layout(location=1) in vec2 a_local;
layout(location=2) in vec2 a_uv;
layout(location=3) in vec2 a_half;
layout(location=4) in vec4 a_params;
layout(location=5) in vec4 a_c1;
layout(location=6) in vec4 a_c2;
uniform vec2 u_view;
out vec2 v_local; out vec2 v_uv; out vec2 v_half; out vec4 v_params; out vec4 v_c1; out vec4 v_c2;
void main() {
  v_local = a_local; v_uv = a_uv; v_half = a_half; v_params = a_params; v_c1 = a_c1; v_c2 = a_c2;
  gl_Position = vec4(a_pos.x / u_view.x * 2.0 - 1.0, 1.0 - a_pos.y / u_view.y * 2.0, 0.0, 1.0);
}
"#;

const FRAG: &str = r#"#version 330 core
in vec2 v_local; in vec2 v_uv; in vec2 v_half; in vec4 v_params; in vec4 v_c1; in vec4 v_c2;
uniform sampler2D u_atlas;
uniform sampler2D u_img;
out vec4 o;
float sd(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - b + r;
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
vec4 pm(vec4 c) { return vec4(c.rgb * c.a, c.a); }
void main() {
  int mode = int(v_params.w + 0.5);
  float r = v_params.x, bw = v_params.y, soft = v_params.z;
  if (mode == 5) {
    o = pm(v_c1) * texture(u_atlas, v_uv).r;
    return;
  }
  float d = sd(v_local, v_half, r);
  float cover = clamp(0.5 - d, 0.0, 1.0);
  if (mode == 0) {
    vec4 c = pm(v_c1);
    if (bw > 0.0) {
      float inner = clamp(0.5 - (d + bw), 0.0, 1.0);
      c = mix(pm(v_c2), pm(v_c1), inner);
    }
    o = c * cover;
  } else if (mode == 1) {
    float s = max(soft * 0.5, 0.5);
    float a = d <= 0.0 ? 1.0 : exp(-(d * d) / (2.0 * s * s));
    o = pm(v_c1) * a;
  } else if (mode == 2) {
    o = texture(u_img, v_uv) * v_c1.a * cover;
  } else if (mode == 3) {
    o = mix(pm(v_c1), pm(v_c2), v_uv.y) * cover;
  } else {
    o = mix(pm(v_c1), pm(v_c2), v_uv.x) * cover;
  }
}
"#;

fn compile(gl: &glow::Context, kind: u32, src: &str) -> Result<glow::Shader, String> {
    unsafe {
        let s = gl.create_shader(kind)?;
        gl.shader_source(s, src);
        gl.compile_shader(s);
        if !gl.get_shader_compile_status(s) {
            return Err(gl.get_shader_info_log(s));
        }
        Ok(s)
    }
}

impl Gfx {
    pub fn new(gl: glow::Context, atlas_size: i32) -> Result<Self, String> {
        unsafe {
            let vs = compile(&gl, glow::VERTEX_SHADER, VERT)?;
            let fs = compile(&gl, glow::FRAGMENT_SHADER, FRAG)?;
            let prog = gl.create_program()?;
            gl.attach_shader(prog, vs);
            gl.attach_shader(prog, fs);
            gl.link_program(prog);
            if !gl.get_program_link_status(prog) {
                return Err(gl.get_program_info_log(prog));
            }
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            let vao = gl.create_vertex_array()?;
            let vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = (FLOATS * 4) as i32;
            let mut off = 0;
            for (loc, n) in [(0u32, 2), (1, 2), (2, 2), (3, 2), (4, 4), (5, 4), (6, 4)] {
                gl.enable_vertex_attrib_array(loc);
                gl.vertex_attrib_pointer_f32(loc, n, glow::FLOAT, false, stride, off);
                off += n * 4;
            }
            let atlas = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(atlas));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                atlas_size,
                atlas_size,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            Ok(Self {
                gl,
                prog,
                vao,
                vbo,
                verts: Vec::with_capacity(FLOATS * 6 * 2048),
                batches: Vec::new(),
                xf: vec![Xf {
                    s: 1.0,
                    tx: 0.0,
                    ty: 0.0,
                }],
                clips: Vec::new(),
                atlas,
                atlas_size,
                width: 1,
                height: 1,
                last_calls: 0,
                last_quads: 0,
            })
        }
    }

    /// Puts the GL state back to its defaults before another library (libmpv) draws into the
    /// same context: it assumes nothing of ours is left bound or enabled.
    pub fn reset_state(&self) {
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.use_program(None);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            for unit in [glow::TEXTURE1, glow::TEXTURE0] {
                gl.active_texture(unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            for cap in [
                glow::BLEND,
                glow::SCISSOR_TEST,
                glow::DEPTH_TEST,
                glow::CULL_FACE,
                glow::STENCIL_TEST,
            ] {
                gl.disable(cap);
            }
            gl.color_mask(true, true, true, true);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.viewport(0, 0, self.width, self.height);
        }
    }

    pub fn renderer(&self) -> String {
        unsafe {
            format!(
                "{} / {}",
                self.gl.get_parameter_string(glow::RENDERER),
                self.gl.get_parameter_string(glow::VERSION)
            )
        }
    }

    pub fn upload_glyph(&self, x: i32, y: i32, w: i32, h: i32, data: &[u8]) {
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                x,
                y,
                w,
                h,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(data)),
            );
        }
    }

    /// A texture from premultiplied RGBA pixels, with mipmaps.
    pub fn make_texture(&self, w: i32, h: i32, rgba: &[u8]) -> Result<glow::Texture, String> {
        unsafe {
            let t = self.gl.create_texture()?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(t));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(rgba)),
            );
            self.gl.generate_mipmap(glow::TEXTURE_2D);
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR_MIPMAP_LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            Ok(t)
        }
    }

    pub fn delete_texture(&self, t: glow::Texture) {
        unsafe { self.gl.delete_texture(t) };
    }

    /// Starts a frame of `width` x `height` physical px. `clear` fills the window first; a
    /// frame that has video under it passes `None`.
    pub fn begin(&mut self, width: i32, height: i32, clear: Option<Color>) {
        self.width = width;
        self.height = height;
        self.verts.clear();
        self.batches.clear();
        self.clips.clear();
        self.xf.truncate(1);
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.gl.viewport(0, 0, width, height);
            self.gl.disable(glow::SCISSOR_TEST);
            if let Some(c) = clear {
                self.gl.clear_color(c[0], c[1], c[2], 1.0);
                self.gl.clear(glow::COLOR_BUFFER_BIT);
            }
        }
    }

    /// Draws what was recorded.
    pub fn end(&mut self) {
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, self.width, self.height);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.use_program(Some(self.prog));
            gl.uniform_2_f32(
                gl.get_uniform_location(self.prog, "u_view").as_ref(),
                self.width as f32,
                self.height as f32,
            );
            gl.uniform_1_i32(gl.get_uniform_location(self.prog, "u_atlas").as_ref(), 0);
            gl.uniform_1_i32(gl.get_uniform_location(self.prog, "u_img").as_ref(), 1);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck_cast(&self.verts),
                glow::STREAM_DRAW,
            );
            self.last_calls = self.batches.len();
            self.last_quads = self.verts.len() / FLOATS / 6;
            for b in &self.batches {
                match b.key.clip {
                    Some([x, y, w, h]) => {
                        gl.enable(glow::SCISSOR_TEST);
                        gl.scissor(x, self.height - y - h, w, h);
                    }
                    None => gl.disable(glow::SCISSOR_TEST),
                }
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, b.key.tex);
                gl.draw_arrays(glow::TRIANGLES, (b.start * 6) as i32, (b.count * 6) as i32);
            }
            gl.active_texture(glow::TEXTURE0);
            gl.disable(glow::SCISSOR_TEST);
        }
    }

    pub fn push_xf(&mut self, scale: f32, tx: f32, ty: f32) {
        let cur = *self.xf.last().unwrap();
        self.xf.push(Xf {
            s: cur.s * scale,
            tx: cur.tx + tx * cur.s,
            ty: cur.ty + ty * cur.s,
        });
    }

    /// Scales by `scale` about the point (`cx`, `cy`) of the current space.
    pub fn push_scale_about(&mut self, scale: f32, cx: f32, cy: f32) {
        self.push_xf(scale, cx * (1.0 - scale), cy * (1.0 - scale));
    }

    pub fn pop_xf(&mut self) {
        if self.xf.len() > 1 {
            self.xf.pop();
        }
    }

    fn map(&self, r: Rect) -> Rect {
        let x = *self.xf.last().unwrap();
        Rect::new(r.x * x.s + x.tx, r.y * x.s + x.ty, r.w * x.s, r.h * x.s)
    }

    pub fn scale(&self) -> f32 {
        self.xf.last().unwrap().s
    }

    pub fn push_clip(&mut self, r: Rect) {
        let m = self.map(r);
        let m = match self.clips.last() {
            Some(c) => m.intersect(c),
            None => m,
        };
        self.clips.push(m);
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn clip_key(&self) -> Option<[i32; 4]> {
        self.clips.last().map(|c| {
            let x0 = c.x.round() as i32;
            let y0 = c.y.round() as i32;
            let x1 = c.right().round() as i32;
            let y1 = c.bottom().round() as i32;
            [x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)]
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn quad(
        &mut self,
        dst: Rect,
        uv: Rect,
        half: (f32, f32),
        p: [f32; 4],
        c1: Color,
        c2: Color,
        tex: Option<glow::Texture>,
    ) {
        if let Some(c) = self.clips.last()
            && (!c.intersects(&dst) || c.w <= 0.0 || c.h <= 0.0)
        {
            return;
        }
        let key = BatchKey {
            tex,
            clip: self.clip_key(),
        };
        match self.batches.last_mut() {
            Some(b) if b.key == key => b.count += 1,
            _ => {
                let start = self.verts.len() / FLOATS / 6;
                self.batches.push(Batch {
                    key,
                    start,
                    count: 1,
                });
            }
        }
        let corners = [
            (dst.x, dst.y, uv.x, uv.y),
            (dst.right(), dst.y, uv.right(), uv.y),
            (dst.x, dst.bottom(), uv.x, uv.bottom()),
            (dst.right(), dst.y, uv.right(), uv.y),
            (dst.right(), dst.bottom(), uv.right(), uv.bottom()),
            (dst.x, dst.bottom(), uv.x, uv.bottom()),
        ];
        let (cx, cy) = (dst.cx(), dst.cy());
        for (x, y, u, v) in corners {
            self.verts
                .extend_from_slice(&[x, y, x - cx, y - cy, u, v, half.0, half.1]);
            self.verts.extend_from_slice(&p);
            self.verts.extend_from_slice(&c1);
            self.verts.extend_from_slice(&c2);
        }
    }

    /// A rounded rectangle, filled, with an optional border of `border` px inside the edge.
    pub fn rrect(&mut self, r: Rect, radius: f32, fill: Color, border: Option<(f32, Color)>) {
        let s = self.scale();
        let m = self.map(r);
        let (bw, bc) = border.map_or((0.0, [0.0; 4]), |(w, c)| (w * s, c));
        self.quad(
            m.inflate(1.0),
            Rect::new(0.0, 0.0, 1.0, 1.0),
            (m.w / 2.0, m.h / 2.0),
            [radius * s, bw, 0.0, Mode::Rect as u32 as f32],
            fill,
            bc,
            None,
        );
    }

    /// A soft glow or shadow around a rounded rectangle, `blur` px wide.
    pub fn glow(&mut self, r: Rect, radius: f32, blur: f32, color: Color) {
        let s = self.scale();
        let m = self.map(r);
        self.quad(
            m.inflate(blur * s * 1.5 + 1.0),
            Rect::new(0.0, 0.0, 1.0, 1.0),
            (m.w / 2.0, m.h / 2.0),
            [radius * s, 0.0, blur * s, Mode::Glow as u32 as f32],
            color,
            [0.0; 4],
            None,
        );
    }

    /// A gradient from `a` to `b`, top to bottom or left to right.
    pub fn gradient(&mut self, r: Rect, radius: f32, vertical: bool, a: Color, b: Color) {
        let s = self.scale();
        let m = self.map(r);
        let mode = if vertical { Mode::GradV } else { Mode::GradH };
        self.quad(
            m,
            Rect::new(0.0, 0.0, 1.0, 1.0),
            (m.w / 2.0, m.h / 2.0),
            [radius * s, 0.0, 0.0, mode as u32 as f32],
            a,
            b,
            None,
        );
    }

    /// A picture cut to `r` (cover fit, centred), with rounded corners and `opacity`.
    pub fn image(
        &mut self,
        r: Rect,
        radius: f32,
        tex: glow::Texture,
        size: (i32, i32),
        opacity: f32,
    ) {
        let s = self.scale();
        let m = self.map(r);
        let (iw, ih) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let want = r.w / r.h.max(0.001);
        let have = iw / ih;
        let (u0, v0, u1, v1) = if have > want {
            let k = want / have;
            ((1.0 - k) / 2.0, 0.0, (1.0 + k) / 2.0, 1.0)
        } else {
            let k = have / want;
            (0.0, (1.0 - k) / 2.0, 1.0, (1.0 + k) / 2.0)
        };
        self.quad(
            m,
            Rect::new(u0, v0, u1 - u0, v1 - v0),
            (m.w / 2.0, m.h / 2.0),
            [radius * s, 0.0, 0.0, Mode::Image as u32 as f32],
            [1.0, 1.0, 1.0, opacity],
            [0.0; 4],
            Some(tex),
        );
    }

    /// A glyph from the atlas: `dst` in the current space, `uv` in atlas texels.
    pub fn glyph(&mut self, dst: Rect, uv: Rect, color: Color) {
        let a = self.atlas_size as f32;
        let m = self.map(dst);
        self.quad(
            m,
            Rect::new(uv.x / a, uv.y / a, uv.w / a, uv.h / a),
            (0.0, 0.0),
            [0.0, 0.0, 0.0, Mode::Glyph as u32 as f32],
            color,
            [0.0; 4],
            None,
        );
    }

    /// Where a point of the current space lands on the screen.
    pub fn to_screen(&self, x: f32, y: f32) -> (f32, f32) {
        let m = self.xf.last().unwrap();
        (x * m.s + m.tx, y * m.s + m.ty)
    }

    #[cfg(test)]
    pub fn calls_recorded(&self) -> usize {
        self.batches.len()
    }

    #[cfg(test)]
    pub fn quads_recorded(&self) -> usize {
        self.verts.len() / FLOATS / 6
    }
}

fn bytemuck_cast(v: &[f32]) -> &[u8] {
    // SAFETY: f32 has no padding and any bit pattern is a valid u8 slice.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_intersect_and_inflate() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.intersect(&b), Rect::new(5.0, 5.0, 5.0, 5.0));
        assert!(a.intersects(&b));
        assert!(!a.intersects(&Rect::new(10.0, 0.0, 5.0, 5.0)));
        assert_eq!(a.inflate(2.0), Rect::new(-2.0, -2.0, 14.0, 14.0));
    }
}

#[cfg(test)]
mod gl_tests {
    use super::*;

    /// A GL context without a screen, or `None` where the machine has none.
    fn context() -> Option<(sdl3::Sdl, sdl3::video::Window, sdl3::video::GLContext, Gfx)> {
        sdl3::hint::set("SDL_VIDEO_DRIVER", "offscreen");
        let sdl = sdl3::init().ok()?;
        let video = sdl.video().ok()?;
        {
            let a = video.gl_attr();
            a.set_context_profile(sdl3::video::GLProfile::Core);
            a.set_context_version(3, 3);
        }
        let window = video.window("t", 64, 64).opengl().build().ok()?;
        let ctx = window.gl_create_context().ok()?;
        let gl = unsafe {
            glow::Context::from_loader_function_cstr(|s| {
                sdl3::sys::video::SDL_GL_GetProcAddress(s.as_ptr())
                    .map_or(std::ptr::null(), |f| f as *const _)
            })
        };
        let gfx = Gfx::new(gl, 256).ok()?;
        Some((sdl, window, ctx, gfx))
    }

    #[test]
    fn shapes_share_a_batch_and_a_picture_or_a_clip_starts_a_new_one() {
        let Some((_sdl, _w, _ctx, mut g)) = context() else {
            eprintln!("skipping: no GL context without a display");
            return;
        };
        g.begin(64, 64, None);
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        for _ in 0..5 {
            g.rrect(r, 2.0, [1.0; 4], None);
            g.glow(r, 2.0, 4.0, [1.0; 4]);
        }
        assert_eq!(g.calls_recorded(), 1, "ten shapes, one draw call");
        g.push_clip(Rect::new(0.0, 0.0, 5.0, 5.0));
        g.rrect(r, 2.0, [1.0; 4], None);
        g.pop_clip();
        assert_eq!(g.calls_recorded(), 2, "a clip is a new batch");
        let t1 = g.make_texture(1, 1, &[255; 4]).unwrap();
        let t2 = g.make_texture(1, 1, &[255; 4]).unwrap();
        g.image(r, 0.0, t1, (1, 1), 1.0);
        g.image(r, 0.0, t1, (1, 1), 1.0);
        g.image(r, 0.0, t2, (1, 1), 1.0);
        assert_eq!(
            g.calls_recorded(),
            4,
            "the same picture twice is one batch, another picture a new one"
        );
        g.rrect(r, 0.0, [1.0; 4], None);
        assert_eq!(g.calls_recorded(), 5);
        g.end();
        assert_eq!(g.last_quads, 5 * 2 + 1 + 3 + 1);
    }

    #[test]
    fn a_shape_outside_the_clip_records_nothing_and_a_scale_moves_the_rect() {
        let Some((_sdl, _w, _ctx, mut g)) = context() else {
            eprintln!("skipping: no GL context without a display");
            return;
        };
        g.begin(64, 64, None);
        g.push_clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        g.rrect(Rect::new(20.0, 20.0, 5.0, 5.0), 0.0, [1.0; 4], None);
        assert_eq!(g.quads_recorded(), 0);
        g.pop_clip();
        g.push_scale_about(2.0, 10.0, 10.0);
        let (x, y) = g.to_screen(10.0, 10.0);
        assert_eq!((x, y), (10.0, 10.0), "the centre stays");
        let (x, y) = g.to_screen(15.0, 5.0);
        assert_eq!((x, y), (20.0, 0.0));
        g.pop_xf();
    }
}
