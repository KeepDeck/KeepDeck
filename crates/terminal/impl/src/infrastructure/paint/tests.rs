use super::*;

fn send<T: Send>() {}

#[test]
fn painter_pane_and_surface_move_to_another_thread() {
    send::<Painter>();
    send::<Pane>();
    send::<PaneSurface>();
}

#[cfg(target_os = "macos")]
mod faults;
#[cfg(target_os = "macos")]
mod offscreen;

#[cfg(target_os = "macos")]
pub(crate) use support::*;

/// What the tests that draw share: one painter (a painter per test would
/// build a FontSystem and a 32 MiB atlas each), and a texture to draw into
/// and read back.
#[cfg(target_os = "macos")]
mod support {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

    use keepdeck_vt::{LineNo, RowId};

    use super::*;
    use crate::domain::frame::{
        CellStyle, CellText, CellWidth, FrameBar, FrameCell, FrameRow, RowPrint,
    };
    use crate::domain::theme::Rgba;
    use crate::infrastructure::macos::fonts::sf_mono;
    use crate::infrastructure::paint::atlas::tests::{filler, whole_layer};

    /// The text size the tests draw at.
    pub(crate) const TEXT: TextSize = TextSize {
        size: 13.0,
        line_height: 16.0,
    };

    /// A screen of `columns` × `rows` cells of `text`, in the theme's
    /// colours.
    pub(crate) fn screen(columns: usize, rows: u64, text: CellText) -> Frame {
        let background = Rgba {
            r: 18,
            g: 18,
            b: 20,
            a: 255,
        };
        let cell = FrameCell {
            text,
            width: CellWidth::Single,
            fg: Rgba {
                r: 212,
                g: 212,
                b: 216,
                a: 255,
            },
            bg: background,
            style: CellStyle::default(),
        };
        Frame {
            rows: (0..rows)
                .map(|line| FrameRow {
                    id: RowId {
                        line: LineNo(line),
                        sub: 0,
                    },
                    start: 0,
                    end: None,
                    continues: false,
                    print: RowPrint::default(),
                    own_widths: None,
                    cells: vec![cell.clone(); columns],
                })
                .collect(),
            offset_px: 0.0,
            cursor: None,
            highlights: Vec::new(),
            background,
            glide: None,
            bar: FrameBar::default(),
            link: None,
        }
    }

    /// Fill what is left of `painter`'s atlas with glyphs no text draws: a
    /// glyph not yet in it finds no room until the tick ends.
    pub(crate) fn fill_atlas(painter: &mut Painter) {
        for glyph in 60_000.. {
            if painter
                .atlas
                .get_or_insert(filler(glyph), whole_layer)
                .is_err()
            {
                return;
            }
        }
    }

    /// Empty the painter's atlas: full, it is compacted at the end of a tick
    /// that drew.
    pub(in crate::infrastructure::paint) fn empty_atlas(painter: &mut Painter) {
        fill_atlas(painter);
        drawing_tick(painter);
    }

    /// A display tick that drew: an empty Frame drawn into a pixel, then the
    /// tick's end.
    pub(in crate::infrastructure::paint) fn drawing_tick(painter: &mut Painter) {
        let mut pane = painter.pane(2.0, TEXT);
        let target = Target::new(
            painter,
            PixelSize {
                width: 1,
                height: 1,
            },
        );
        let nothing = Arc::new(Frame {
            rows: Vec::new(),
            offset_px: 0.0,
            cursor: None,
            highlights: Vec::new(),
            background: Rgba {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            },
            glide: None,
            bar: FrameBar::default(),
            link: None,
        });
        painter.draw(&mut pane, &target.view, &nothing);
        assert!(pane.shows().is_some(), "an empty Frame is drawn whole");
        painter.end_tick();
    }

    /// The painter of SF Mono the tests share. A test that failed holding it
    /// leaves it as it was: the next takes it over.
    pub(in crate::infrastructure::paint) fn painter() -> MutexGuard<'static, Painter> {
        static PAINTER: OnceLock<Mutex<Painter>> = OnceLock::new();
        PAINTER
            .get_or_init(|| {
                Mutex::new(Painter::new(sf_mono(), |_| {}).expect("a painter of SF Mono"))
            })
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A texture of [`Painter::FORMAT`] on the painter's device that can be
    /// read back.
    pub(in crate::infrastructure::paint) struct Target {
        texture: wgpu::Texture,
        pub view: wgpu::TextureView,
        size: PixelSize,
    }

    impl Target {
        pub fn new(painter: &Painter, size: PixelSize) -> Target {
            let texture = painter.gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("test/target"),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: Painter::FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            Target {
                texture,
                view,
                size,
            }
        }

        /// Its pixels, rows top to bottom, each left to right.
        pub fn read(&self, painter: &Painter) -> Vec<Rgba> {
            let Gpu { device, queue, .. } = &painter.gpu;
            let row = self.size.width * 4;
            let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("test/readback"),
                size: u64::from(padded * self.size.height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test/readback"),
            });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(self.size.height),
                    },
                },
                extent(self.size),
            );
            queue.submit([encoder.finish()]);

            let slice = buffer.slice(..);
            let (mapped, map) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = mapped.send(result);
            });
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("the copy finishes");
            map.recv()
                .expect("the map answers")
                .expect("the buffer maps");
            let bytes = slice.get_mapped_range().expect("the mapped bytes");
            let pixels = bytes
                .chunks(padded as usize)
                .flat_map(|line| line[..row as usize].as_chunks::<4>().0)
                .map(|&[b, g, r, a]| Rgba { r, g, b, a })
                .collect();
            drop(bytes);
            buffer.unmap();
            pixels
        }
    }

    fn extent(size: PixelSize) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        }
    }
}
