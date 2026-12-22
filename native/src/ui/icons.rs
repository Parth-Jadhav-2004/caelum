//! GPUI's monochrome SVG shader applies text contrast correction on Windows.
//! Render the original paths in their theme color to preserve stroke coverage.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Symbol {
    Mark,
    Brand(&'static [u8]),
    Lucide(Icon),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Raster {
    icon: Symbol,
    color: Hsla,
    side: DevicePixels,
    offset: Point<i8>,
}

#[derive(Default)]
struct IconCache(HashMap<Raster, Arc<RenderImage>>);
impl Global for IconCache {}

impl Raster {
    fn image(self, cx: &mut App) -> Option<Arc<RenderImage>> {
        if let Some(image) = cx.try_global::<IconCache>().and_then(|c| c.0.get(&self)) {
            return Some(image.clone());
        }
        let image = self.render(&cx.svg_renderer())?;
        let cache = &mut cx.default_global::<IconCache>().0;
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(self, image.clone());
        Some(image)
    }

    fn render(self, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
        let (bytes, artwork) = match self.icon {
            Symbol::Lucide(icon) => (Assets.load(&icon.path()).ok()??, 24.),
            Symbol::Brand(data) => (Cow::Borrowed(data), 24.),
            Symbol::Mark => (
                Cow::Borrowed(include_bytes!("../../../website/mark.svg").as_slice()),
                40.,
            ),
        };
        let source = std::str::from_utf8(&bytes).ok()?;
        let stroke = match self.icon {
            Symbol::Brand(_) => "currentColor",
            _ => source.split_once("stroke=\"")?.1.split_once('"')?.0,
        };
        let rgba = self.color.to_rgb();
        let [r, g, b, a] = [rgba.r, rgba.g, rgba.b, rgba.a].map(|n| (n * 255.).round() as u8);
        // The atlas snaps image bounds to device pixels. Preserve the icon's
        // position within that pixel in the SVG view box, including at 125%.
        let inset = if matches!(self.icon, Symbol::Brand(_)) {
            1.
        } else {
            0.
        };
        let units = artwork + 2. * inset;
        let shift = self
            .offset
            .map(|n| -f32::from(n) * units / (4. * self.side.0 as f32));
        // Developer marks can reach the edges of their 24-unit artwork.
        // Leave a unit on each side for fractional pixel offsets.
        let svg = source
            .replace(stroke, &format!("#{r:02x}{g:02x}{b:02x}{a:02x}"))
            .replacen(
                &format!("viewBox=\"0 0 {artwork} {artwork}\""),
                &format!(
                    "viewBox=\"{} {} {units} {units}\"",
                    shift.x - inset,
                    shift.y - inset
                ),
                1,
            );
        let tree = renderer.parse_svg(svg.as_bytes()).ok()?;
        renderer
            .render_parsed(&tree, SvgSize::ExactSize(size(self.side, self.side)))
            .ok()
    }
}

pub(super) fn symbol(icon: Symbol, width: f32, color: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let scale = window.scale_factor();
            let side = DevicePixels((width * scale).round() as i32);
            let origin = bounds
                .center()
                .map(|n| f32::from(n) * scale - side.0 as f32 / 2.);
            let raster = Raster {
                icon,
                color,
                side,
                offset: origin.map(|n| ((n - n.round()) * 4.).round() as i8),
            };
            if let Some(image) = raster.image(cx) {
                let edge = px(side.0 as f32 / scale);
                let target = Bounds::new(origin.map(|n| px(n.round() / scale)), size(edge, edge));
                let _ = window.paint_image(target, target, Corners::default(), image, 0, false);
            }
        },
    )
    .flex_shrink_0()
    .size(px(width))
}

#[cfg(test)]
mod tests {
    use super::{Arc, Assets, DevicePixels, Icon, Raster, SvgRenderer, Symbol, point, rgb};

    #[test]
    fn brand_and_lucide_retain_theme_color_and_subpixel_alignment() {
        let renderer = SvgRenderer::new(Arc::new(Assets));
        for (icon, side) in [
            (Symbol::Mark, 40),
            (
                Symbol::Brand(include_bytes!("../../assets/brands/openai.svg")),
                40,
            ),
            (
                Symbol::Brand(include_bytes!("../../assets/brands/cohere.svg")),
                40,
            ),
            (
                Symbol::Brand(include_bytes!("../../assets/brands/nvidia.svg")),
                40,
            ),
            (
                Symbol::Brand(include_bytes!("../../assets/brands/huggingface.svg")),
                40,
            ),
            (Symbol::Lucide(Icon::House), 24),
            (Symbol::Lucide(Icon::OctagonX), 24),
            (Symbol::Lucide(Icon::Info), 24),
        ] {
            let center = |offset| {
                let raster = Raster {
                    icon,
                    side: DevicePixels(side),
                    color: rgb(0x2468ac).into(),
                    offset: point(offset, 0),
                };
                let image = raster.render(&renderer).unwrap();
                let (pixels, extra) = image.as_bytes(0).unwrap().as_chunks::<4>();
                assert!(extra.is_empty());
                if matches!(icon,Symbol::Brand(bytes) if !String::from_utf8_lossy(bytes).contains("currentColor"))
                {
                    assert!(pixels.iter().any(|p| p[3] == 255 && p[0] != p[2]));
                } else {
                    assert!(pixels.contains(&[0xac, 0x68, 0x24, 255]));
                }
                let mut sum = 0.;
                let mut weight = 0.;
                for (i, pixel) in pixels.iter().enumerate() {
                    let alpha = f32::from(pixel[3]);
                    sum += (i % side as usize) as f32 * alpha;
                    weight += alpha;
                }
                sum / weight
            };
            assert!((center(2) - center(0) - 0.5).abs() < 0.1);
        }
    }
}
