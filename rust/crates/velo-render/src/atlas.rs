use cosmic_text::{CacheKey, FontSystem, SwashCache, SwashContent};
use std::collections::HashMap;

pub const ATLAS_SIZE: u32 = 2048;

#[derive(Debug, Clone, Copy)]
pub struct AtlasEntry {
    pub uv_pos: [f32; 2],
    pub uv_size: [f32; 2],
    pub width: f32,
    pub height: f32,
    pub left: f32,
    pub top: f32,
    pub is_color: bool,
}

pub struct GlyphAtlas {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    entries: HashMap<CacheKey, Option<AtlasEntry>>,
    cur_x: u32,
    cur_y: u32,
    row_h: u32,
    pub needs_redraw: bool,
}

impl GlyphAtlas {
    pub fn new(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("velo_glyph_atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            entries: HashMap::with_capacity(1024),
            cur_x: 1,
            cur_y: 1,
            row_h: 0,
            needs_redraw: false,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.cur_x = 1;
        self.cur_y = 1;
        self.row_h = 0;
        self.needs_redraw = true;
    }

    pub fn get_or_insert(
        &mut self,
        queue: &wgpu::Queue,
        font_system: &mut FontSystem,
        swash_cache: &mut SwashCache,
        key: CacheKey,
    ) -> Option<AtlasEntry> {
        if let Some(cached) = self.entries.get(&key) {
            return *cached;
        }
        let image = swash_cache.get_image_uncached(font_system, key)?;
        let w = image.placement.width;
        let h = image.placement.height;
        if w == 0 || h == 0 {
            self.entries.insert(key, None);
            return None;
        }

        if w + 2 > ATLAS_SIZE || h + 2 > ATLAS_SIZE {
            self.entries.insert(key, None);
            return None;
        }

        if self.cur_x + w + 1 > ATLAS_SIZE {
            self.cur_x = 1;
            self.cur_y += self.row_h + 1;
            self.row_h = 0;
        }
        if self.cur_y + h + 1 > ATLAS_SIZE {
            // Atlas full: reset shelf allocator and signal full redraw next pass.
            self.clear();
        }

        let x = self.cur_x;
        let y = self.cur_y;
        self.cur_x += w + 1;
        self.row_h = self.row_h.max(h);

        let (rgba, is_color) = match image.content {
            SwashContent::Mask => {
                let mut buf = Vec::with_capacity((w * h * 4) as usize);
                for &a in &image.data {
                    buf.extend_from_slice(&[255, 255, 255, a]);
                }
                (buf, false)
            }
            SwashContent::Color => (image.data, true),
            SwashContent::SubpixelMask => {
                let mut buf = Vec::with_capacity((w * h * 4) as usize);
                for chunk in image.data.chunks_exact(3) {
                    let a = ((chunk[0] as u16 + chunk[1] as u16 + chunk[2] as u16) / 3) as u8;
                    buf.extend_from_slice(&[255, 255, 255, a]);
                }
                (buf, false)
            }
        };

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );

        let inv = 1.0 / ATLAS_SIZE as f32;
        let entry = AtlasEntry {
            uv_pos: [x as f32 * inv, y as f32 * inv],
            uv_size: [w as f32 * inv, h as f32 * inv],
            width: w as f32,
            height: h as f32,
            left: image.placement.left as f32,
            top: image.placement.top as f32,
            is_color,
        };
        self.entries.insert(key, Some(entry));
        Some(entry)
    }
}
