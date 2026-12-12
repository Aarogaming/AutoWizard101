//! Reads successive 800x420 BGRA frames and emits Maelstrom click intents for the practice adapter.
use maelstrom_core::maelstrom_vm::{SharedUiLayout, WrapperAction};
use maelstrom_core::viewport_grid::NormalizedPoint;
use maelstrom_reflex::template_finder::connected_pixel_regions;
use std::io::{self, Read, Write};
fn main() -> io::Result<()> {
    let (width, height) = (800, 420);
    let mut frame = vec![0; width * height * 4];
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    while input.read_exact(&mut frame).is_ok() {
        let boxes = connected_pixel_regions(
            &frame,
            width,
            height,
            |b, g, r, _| r > 245 && (198..=216).contains(&g) && (90..=112).contains(&b),
            |w, h, count| (45..=60).contains(&w) && (30..=60).contains(&h) && count > 1000,
        );
        if let [region] = boxes.as_slice() {
            let point = NormalizedPoint::new_clamped(
                (region.left + region.right) as f32 / (2 * width) as f32,
                (region.top + region.bottom) as f32 / (2 * height) as f32,
            );
            if let WrapperAction::ClickAt(x, y) =
                SharedUiLayout::wrapper_action_click(point, width as u32, height as u32)
            {
                writeln!(output, "{x} {y}")?;
            }
        } else {
            writeln!(output, "wait")?;
        }
        output.flush()?;
    }
    Ok(())
}
