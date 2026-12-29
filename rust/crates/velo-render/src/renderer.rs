use crate::atlas::GlyphAtlas;
use bytemuck::{Pod, Zeroable};
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache};
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HandleError, HasDisplayHandle,
    HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle,
};
use std::ffi::c_void;
use std::fs;
use std::ptr::NonNull;
use velo_config::{CursorStyle, ThemePalette, VeloConfig};
use velo_term::{Cell, CellFlags, DividerRect, PaneRect, Selection, TermState};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct QuadInstance {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub uv_pos: [f32; 2],
    pub uv_size: [f32; 2],
    pub color: [f32; 4],
    pub mode: u32,
    pub _pad: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    viewport: [f32; 2],
    _pad: [f32; 2],
}

/// Wrapper around an Android `ANativeWindow*` pointer implementing `raw-window-handle`.
/// Callers must guarantee `wgpu::Surface` is dropped strictly before calling `ANativeWindow_release`.
pub struct AndroidSurfaceHandle {
    window: NonNull<c_void>,
}

unsafe impl Send for AndroidSurfaceHandle {}
unsafe impl Sync for AndroidSurfaceHandle {}

impl AndroidSurfaceHandle {
    pub unsafe fn new(window: *mut c_void) -> Option<Self> {
        NonNull::new(window).map(|window| Self { window })
    }
}

impl HasWindowHandle for AndroidSurfaceHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = AndroidNdkWindowHandle::new(self.window);
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(handle)) })
    }
}

impl HasDisplayHandle for AndroidSurfaceHandle {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let handle = AndroidDisplayHandle::new();
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Android(handle)) })
    }
}

/// Owned snapshot of a pane's visible state so GPU rendering runs completely lock-free.
pub struct PaneSnapshot {
    pub pane_id: u64,
    pub rect: PaneRect,
    pub cols: usize,
    pub rows: usize,
    pub visible_cells: Vec<Cell>,
    pub abs_row_base: usize,
    pub cursor_col: usize,
    pub cursor_row: usize,
    pub cursor_visible: bool,
    pub at_bottom: bool,
    pub selection: Selection,
    pub active: bool,
}

impl PaneSnapshot {
    pub fn from_term(
        pane_id: u64,
        rect: PaneRect,
        term: &TermState,
        selection: Selection,
        active: bool,
    ) -> Self {
        let grid = &term.grid;
        let cols = grid.cols();
        let rows = grid.rows();
        let mut visible_cells = Vec::with_capacity(cols * rows);
        for r in 0..rows {
            let row_slice = grid.visible_row(r);
            visible_cells.extend_from_slice(&row_slice[..cols]);
        }
        Self {
            pane_id,
            rect,
            cols,
            rows,
            visible_cells,
            abs_row_base: grid.view_to_abs_row(0),
            cursor_col: grid.cursor.col,
            cursor_row: grid.cursor.row,
            cursor_visible: grid.cursor_visible,
            at_bottom: grid.viewport_offset() == 0,
            selection,
            active,
        }
    }

    #[inline]
    fn row(&self, r: usize) -> &[Cell] {
        let start = r * self.cols;
        &self.visible_cells[start..start + self.cols]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CellMetrics {
    pub cell_w: f32,
    pub cell_h: f32,
    pub font_px: f32,
    pub line_px: f32,
    pub baseline: f32,
}

pub struct VeloRenderer {
    instance: wgpu::Instance,
    surface: Option<wgpu::Surface<'static>>,
    surface_config: Option<wgpu::SurfaceConfiguration>,
    adapter: Option<wgpu::Adapter>,
    device: Option<wgpu::Device>,
    queue: Option<wgpu::Queue>,
    pipeline: Option<wgpu::RenderPipeline>,
    uniform_buf: Option<wgpu::Buffer>,
    bind_group: Option<wgpu::BindGroup>,
    atlas: Option<GlyphAtlas>,
    instance_buf: Option<wgpu::Buffer>,
    instance_cap: usize,
    font_system: FontSystem,
    swash_cache: SwashCache,
    line_buf: Buffer,
    primary_family: String,
    custom_font_path: Option<String>,
    bundled_font: Vec<u8>,
    density: f32,
    metrics: CellMetrics,
    width: u32,
    height: u32,
    quads_scratch: Vec<QuadInstance>,
}

impl VeloRenderer {
    pub fn new(bundled_font: Vec<u8>, density: f32, config: &VeloConfig) -> Self {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            ..Default::default()
        });

        let mut db = cosmic_text::fontdb::Database::new();
        let mut primary_family = "monospace".to_string();
        if !bundled_font.is_empty() {
            let ids = db.load_font_source(cosmic_text::fontdb::Source::Binary(
                std::sync::Arc::new(bundled_font.clone()),
            ));
            if let Some(first_id) = ids.first() {
                if let Some(face) = db.face(*first_id) {
                    if let Some((name, _)) = face.families.first() {
                        primary_family = name.clone();
                    }
                }
            }
        }
        let mut font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        if let Some(ref custom) = config.font_path {
            if let Ok(bytes) = fs::read(custom) {
                let ids = font_system.db_mut().load_font_source(
                    cosmic_text::fontdb::Source::Binary(std::sync::Arc::new(bytes)),
                );
                if let Some(first_id) = ids.first() {
                    if let Some(face) = font_system.db().face(*first_id) {
                        if let Some((name, _)) = face.families.first() {
                            primary_family = name.clone();
                        }
                    }
                }
            }
        }

        let density = density.max(1.0);
        let init_metrics = Metrics::new(config.font_size * density, config.font_size * density * config.line_height);
        let line_buf = Buffer::new(&mut font_system, init_metrics);

        let mut renderer = Self {
            instance,
            surface: None,
            surface_config: None,
            adapter: None,
            device: None,
            queue: None,
            pipeline: None,
            uniform_buf: None,
            bind_group: None,
            atlas: None,
            instance_buf: None,
            instance_cap: 0,
            font_system,
            swash_cache: SwashCache::new(),
            line_buf,
            primary_family,
            custom_font_path: config.font_path.clone(),
            bundled_font,
            density,
            metrics: CellMetrics {
                cell_w: (config.font_size * density * 0.6).ceil(),
                cell_h: (config.font_size * density * config.line_height).ceil(),
                font_px: config.font_size * density,
                line_px: config.font_size * density * config.line_height,
                baseline: config.font_size * density * 0.9,
            },
            width: 1,
            height: 1,
            quads_scratch: Vec::with_capacity(8192),
        };
        renderer.recompute_metrics(config);
        renderer
    }

    pub fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    pub fn viewport_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some() && self.device.is_some()
    }

    /// Attaches an `ANativeWindow` pointer and initializes or reconfigures the `wgpu` pipeline.
    ///
    /// # Safety
    /// `native_window` must be a valid acquired `ANativeWindow*` pointer that stays alive until
    /// `detach_surface()` is called.
    pub unsafe fn attach_surface(
        &mut self,
        native_window: *mut c_void,
        width: u32,
        height: u32,
        fps_cap: u32,
    ) -> Result<(), String> {
        self.detach_surface();
        let handle = AndroidSurfaceHandle::new(native_window)
            .ok_or_else(|| "null ANativeWindow pointer".to_string())?;
        let raw_surface = self
            .instance
            .create_surface(handle)
            .map_err(|e| format!("create_surface failed: {e}"))?;
        // Safety: surface is strictly dropped inside `detach_surface()` before ANativeWindow_release.
        let surface: wgpu::Surface<'static> = std::mem::transmute(raw_surface);

        if self.device.is_none() {
            let adapter = pollster_block(self.instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            }))
            .or_else(|| {
                pollster_block(self.instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: true,
                }))
            })
            .ok_or_else(|| "no compatible Vulkan/GLES wgpu adapter found".to_string())?;

            let (device, queue) = pollster_block(adapter.request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("velo_device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            ))
            .map_err(|e| format!("request_device failed: {e}"))?;

            self.init_pipeline(&device, &adapter, &surface);
            self.adapter = Some(adapter);
            self.device = Some(device);
            self.queue = Some(queue);
        }

        self.width = width.max(1);
        self.height = height.max(1);
        let config = self.build_surface_config(self.width, self.height, fps_cap, &surface)?;
        if let Some(ref device) = self.device {
            surface.configure(device, &config);
        }
        self.surface_config = Some(config);
        self.surface = Some(surface);
        Ok(())
    }

    pub fn resize_surface(&mut self, width: u32, height: u32, fps_cap: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        if let (Some(surface), Some(device)) = (&self.surface, &self.device) {
            if let Ok(config) = self.build_surface_config(self.width, self.height, fps_cap, surface) {
                surface.configure(device, &config);
                self.surface_config = Some(config);
            }
        }
    }

    pub fn detach_surface(&mut self) {
        // Drop wgpu::Surface before Android releases the underlying ANativeWindow.
        self.surface = None;
        self.surface_config = None;
    }

    fn build_surface_config(
        &self,
        width: u32,
        height: u32,
        fps_cap: u32,
        surface: &wgpu::Surface<'static>,
    ) -> Result<wgpu::SurfaceConfiguration, String> {
        let adapter = self
            .adapter
            .as_ref()
            .ok_or_else(|| "missing adapter".to_string())?;
        let caps = surface.get_capabilities(adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or_else(|| caps.formats[0]);
        // Use native compositor vsync (`Fifo`) on Android to avoid Mailbox acquire stalls on Mali/Adreno.
        let _ = fps_cap;
        let present_mode = wgpu::PresentMode::Fifo;
        let alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Opaque);
        Ok(wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        })
    }

    fn init_pipeline(
        &mut self,
        device: &wgpu::Device,
        adapter: &wgpu::Adapter,
        surface: &wgpu::Surface<'static>,
    ) {
        let caps = surface.get_capabilities(adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or_else(|| caps.formats[0]);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("velo_quad_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let atlas = GlyphAtlas::new(device);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("velo_atlas_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("velo_uniforms"),
            contents: bytemuck::cast_slice(&[Uniforms {
                viewport: [self.width as f32, self.height as f32],
                _pad: [0.0, 0.0],
            }]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("velo_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("velo_bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("velo_pipeline_layout"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("velo_quad_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<QuadInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 16,
                            shader_location: 2,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 24,
                            shader_location: 3,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 32,
                            shader_location: 4,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32,
                            offset: 48,
                            shader_location: 5,
                        },
                    ],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        self.atlas = Some(atlas);
        self.uniform_buf = Some(uniform_buf);
        self.bind_group = Some(bind_group);
        self.pipeline = Some(pipeline);
        self.instance_buf = None;
        self.instance_cap = 0;
    }

    pub fn recompute_metrics(&mut self, config: &VeloConfig) {
        if config.font_path != self.custom_font_path {
            self.custom_font_path = config.font_path.clone();
            let mut db = cosmic_text::fontdb::Database::new();
            let mut family = "monospace".to_string();
            if !self.bundled_font.is_empty() {
                let ids = db.load_font_source(cosmic_text::fontdb::Source::Binary(
                    std::sync::Arc::new(self.bundled_font.clone()),
                ));
                if let Some(first_id) = ids.first() {
                    if let Some(face) = db.face(*first_id) {
                        if let Some((name, _)) = face.families.first() {
                            family = name.clone();
                        }
                    }
                }
            }
            if let Some(ref p) = self.custom_font_path {
                if let Ok(bytes) = fs::read(p) {
                    let ids = db.load_font_source(cosmic_text::fontdb::Source::Binary(
                        std::sync::Arc::new(bytes),
                    ));
                    if let Some(first_id) = ids.first() {
                        if let Some(face) = db.face(*first_id) {
                            if let Some((name, _)) = face.families.first() {
                                family = name.clone();
                            }
                        }
                    }
                }
            }
            self.font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
            self.primary_family = family;
            if let Some(atlas) = self.atlas.as_mut() {
                atlas.clear();
            }
        }

        let font_px = (config.font_size * self.density).max(10.0);
        let line_px = (font_px * config.line_height).ceil().max(font_px);
        let metrics = Metrics::new(font_px, line_px);
        self.line_buf = Buffer::new(&mut self.font_system, metrics);
        self.line_buf
            .set_size(&mut self.font_system, Some(4096.0), Some(line_px * 2.0));
        let attrs = Attrs::new().family(Family::Name(&self.primary_family));
        self.line_buf
            .set_text(&mut self.font_system, "M", attrs, Shaping::Advanced);
        self.line_buf.shape_until_scroll(&mut self.font_system, false);

        let mut cell_w = (font_px * 0.6).ceil();
        let mut baseline = font_px * 0.85;
        if let Some(run) = self.line_buf.layout_runs().next() {
            baseline = run.line_y;
            if let Some(g) = run.glyphs.first() {
                if g.w > 1.0 {
                    cell_w = g.w.ceil();
                }
            }
        }

        self.metrics = CellMetrics {
            cell_w: cell_w.max(4.0),
            cell_h: line_px.max(8.0),
            font_px,
            line_px,
            baseline,
        };
    }

    pub fn render_frame(
        &mut self,
        panes: &[PaneSnapshot],
        dividers: &[DividerRect],
        palette: &ThemePalette,
        config: &VeloConfig,
    ) -> Result<bool, String> {
        let Some(surface) = self.surface.as_ref() else {
            return Ok(false);
        };
        let Some(device) = self.device.as_ref() else {
            return Ok(false);
        };
        let Some(queue) = self.queue.as_ref() else {
            return Ok(false);
        };
        let Some(pipeline) = self.pipeline.as_ref() else {
            return Ok(false);
        };
        let Some(uniform_buf) = self.uniform_buf.as_ref() else {
            return Ok(false);
        };
        let Some(bind_group) = self.bind_group.as_ref() else {
            return Ok(false);
        };

        let output = match surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                if let Some(ref cfg) = self.surface_config {
                    surface.configure(device, cfg);
                }
                return Ok(true);
            }
            Err(wgpu::SurfaceError::Timeout) => return Ok(false),
            Err(e) => return Err(format!("acquire frame failed: {e}")),
        };

        self.quads_scratch.clear();
        let m = self.metrics;
        let attrs_base = Attrs::new().family(Family::Name(&self.primary_family));
        let mut line_text = String::with_capacity(256);

        // Pass 1: backgrounds, selections, cursors, pane borders.
        for pane in panes {
            let cols = pane.cols;
            let rows = pane.rows;
            let ox = pane.rect.x;
            let oy = pane.rect.y;

            // Active pane subtle outline border.
            if panes.len() > 1 && pane.active {
                let b = 2.0;
                let c = palette.pane_border_active;
                push_rect(&mut self.quads_scratch, ox, oy, pane.rect.w, b, c);
                push_rect(&mut self.quads_scratch, ox, oy + pane.rect.h - b, pane.rect.w, b, c);
                push_rect(&mut self.quads_scratch, ox, oy, b, pane.rect.h, c);
                push_rect(&mut self.quads_scratch, ox + pane.rect.w - b, oy, b, pane.rect.h, c);
            }

            for r in 0..rows {
                let y = oy + r as f32 * m.cell_h;
                if y >= oy + pane.rect.h {
                    break;
                }
                let abs_row = pane.abs_row_base + r;
                let row_cells = pane.row(r);
                for (c, cell) in row_cells.iter().enumerate().take(cols) {
                    if cell.flags.contains(CellFlags::WIDE_CONT) {
                        continue;
                    }
                    let x = ox + c as f32 * m.cell_w;
                    if x >= ox + pane.rect.w {
                        break;
                    }
                    let w = if cell.flags.contains(CellFlags::WIDE) {
                        m.cell_w * 2.0
                    } else {
                        m.cell_w
                    };
                    let (_, bg) = cell.resolved_colors(palette);
                    if bg != palette.background {
                        push_rect(&mut self.quads_scratch, x, y, w, m.cell_h, bg);
                    }
                    if pane.selection.contains(abs_row, c) {
                        push_rect(&mut self.quads_scratch, x, y, w, m.cell_h, palette.selection_bg);
                    }
                }
            }

            // Cursor quad (only when viewing live screen bottom).
            if pane.cursor_visible && pane.at_bottom {
                let cx = ox + pane.cursor_col as f32 * m.cell_w;
                let cy = oy + pane.cursor_row as f32 * m.cell_h;
                if cx < ox + pane.rect.w && cy < oy + pane.rect.h {
                    let color = if pane.active {
                        palette.cursor
                    } else {
                        [palette.cursor[0], palette.cursor[1], palette.cursor[2], 0.35]
                    };
                    match config.cursor_style {
                        CursorStyle::Block => {
                            push_rect(&mut self.quads_scratch, cx, cy, m.cell_w, m.cell_h, color);
                        }
                        CursorStyle::Beam => {
                            push_rect(&mut self.quads_scratch, cx, cy, (2.0 * self.density).max(2.0), m.cell_h, color);
                        }
                        CursorStyle::Underline => {
                            let h = (2.0 * self.density).max(2.0);
                            push_rect(&mut self.quads_scratch, cx, cy + m.cell_h - h, m.cell_w, h, color);
                        }
                    }
                }
            }
        }

        // Split dividers.
        for d in dividers {
            push_rect(&mut self.quads_scratch, d.x, d.y, d.w, d.h, palette.pane_border);
        }

        // Pass 2: shaped glyphs via cosmic-text (supports ligatures & Nerd Font fallback).
        if let Some(atlas) = self.atlas.as_mut() {
            for pane in panes {
                let cols = pane.cols;
                let rows = pane.rows;
                let ox = pane.rect.x;
                let oy = pane.rect.y;
                let max_x = ox + pane.rect.w;
                let max_y = oy + pane.rect.h;

                for r in 0..rows {
                    let y = oy + r as f32 * m.cell_h;
                    if y >= max_y {
                        break;
                    }
                    let row_cells = pane.row(r);
                    line_text.clear();
                    let mut has_non_space = false;
                    let mut byte_to_col = Vec::with_capacity(cols + 1);
                    for (c, cell) in row_cells.iter().enumerate().take(cols) {
                        if cell.flags.contains(CellFlags::WIDE_CONT) {
                            continue;
                        }
                        if cell.ch != ' ' {
                            has_non_space = true;
                        }
                        let start_byte = line_text.len();
                        line_text.push(cell.ch);
                        for _ in start_byte..line_text.len() {
                            byte_to_col.push(c);
                        }
                    }

                    // Draw underline / strikethrough bars directly.
                    for (c, cell) in row_cells.iter().enumerate().take(cols) {
                        if cell.flags.contains(CellFlags::WIDE_CONT) {
                            continue;
                        }
                        let x = ox + c as f32 * m.cell_w;
                        if x >= max_x {
                            break;
                        }
                        let (fg, _) = cell.resolved_colors(palette);
                        let w = if cell.flags.contains(CellFlags::WIDE) {
                            m.cell_w * 2.0
                        } else {
                            m.cell_w
                        };
                        if cell.flags.contains(CellFlags::UNDERLINE) {
                            push_rect(&mut self.quads_scratch, x, y + m.cell_h - 2.0, w, 1.5, fg);
                        }
                        if cell.flags.contains(CellFlags::STRIKE) {
                            push_rect(&mut self.quads_scratch, x, y + m.cell_h * 0.5, w, 1.5, fg);
                        }
                    }

                    if !has_non_space {
                        continue;
                    }

                    self.line_buf.set_text(
                        &mut self.font_system,
                        &line_text,
                        attrs_base,
                        Shaping::Advanced,
                    );
                    self.line_buf
                        .shape_until_scroll(&mut self.font_system, false);

                    for run in self.line_buf.layout_runs() {
                        for glyph in run.glyphs {
                            let col = byte_to_col
                                .get(glyph.start)
                                .copied()
                                .unwrap_or(0)
                                .min(cols.saturating_sub(1));
                            let cell = row_cells[col];
                            if cell.ch == ' ' {
                                continue;
                            }
                            let (mut fg, _) = cell.resolved_colors(palette);
                            if pane.active
                                && pane.cursor_visible
                                && pane.at_bottom
                                && config.cursor_style == CursorStyle::Block
                                && r == pane.cursor_row
                                && col == pane.cursor_col
                            {
                                fg = palette.background;
                            }

                            let physical = glyph.physical((0.0, 0.0), 1.0);
                            if let Some(entry) = atlas.get_or_insert(
                                queue,
                                &mut self.font_system,
                                &mut self.swash_cache,
                                physical.cache_key,
                            ) {
                                let gx = ox + col as f32 * m.cell_w + entry.left;
                                let gy = y + m.baseline - entry.top;
                                if gx >= max_x || gy >= max_y || gx + entry.width <= ox {
                                    continue;
                                }
                                self.quads_scratch.push(QuadInstance {
                                    pos: [gx, gy],
                                    size: [entry.width, entry.height],
                                    uv_pos: entry.uv_pos,
                                    uv_size: entry.uv_size,
                                    color: fg,
                                    mode: if entry.is_color { 2 } else { 1 },
                                    _pad: [0; 3],
                                });
                            }
                        }
                    }
                }
            }
        }

        let uniforms = Uniforms {
            viewport: [self.width as f32, self.height as f32],
            _pad: [0.0, 0.0],
        };
        queue.write_buffer(uniform_buf, 0, bytemuck::cast_slice(&[uniforms]));

        let count = self.quads_scratch.len();
        if count > 0 {
            if count > self.instance_cap || self.instance_buf.is_none() {
                let next_cap = count.next_power_of_two().max(4096);
                let byte_size = (next_cap * std::mem::size_of::<QuadInstance>()) as u64;
                self.instance_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("velo_instance_buf"),
                    size: byte_size,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.instance_cap = next_cap;
            }
            if let Some(ref ibuf) = self.instance_buf {
                queue.write_buffer(ibuf, 0, bytemuck::cast_slice(&self.quads_scratch));
            }
        }

        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let bg = palette.background;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("velo_encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("velo_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: bg[0] as f64,
                            g: bg[1] as f64,
                            b: bg[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            if count > 0 {
                if let Some(ref ibuf) = self.instance_buf {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, bind_group, &[]);
                    pass.set_vertex_buffer(0, ibuf.slice(..));
                    pass.draw(0..6, 0..count as u32);
                }
            }
        }
        queue.submit(std::iter::once(encoder.finish()));
        output.present();

        let retry = self.atlas.as_mut().map_or(false, |a| {
            let r = a.needs_redraw;
            a.needs_redraw = false;
            r
        });
        Ok(retry)
    }
}

#[inline]
fn push_rect(out: &mut Vec<QuadInstance>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
    out.push(QuadInstance {
        pos: [x, y],
        size: [w, h],
        uv_pos: [0.0, 0.0],
        uv_size: [0.0, 0.0],
        color,
        mode: 0,
        _pad: [0; 3],
    });
}

/// Minimal synchronous future poller for one-shot wgpu adapter/device creation.
fn pollster_block<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn noop(_: *const ()) {}
    fn clone(p: *const ()) -> RawWaker {
        RawWaker::new(p, &VTABLE)
    }
    const VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}
