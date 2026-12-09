//! Viewport paint-path spike (task 1.2).
//!
//! Answers one question before the shell depends on an answer: can this
//! toolkit draw a CAD-sized wireframe and shaded faces, opaque, at frame rate?
//!
//! ```sh
//! cargo run -p cadio-app --example viewport_spike -- --segments 10000 --faces 200
//! ```
//!
//! Prints paint timings and the frame interval it actually achieves. Not part
//! of the application: a measurement harness, deleted once the numbers are in.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::*;

const FOCAL: f32 = 900.;
const DISTANCE: f32 = 4.0;

struct Frame {
    segments: Vec<(Point<Pixels>, Point<Pixels>)>,
    faces: Vec<(Bounds<Pixels>, Rgba)>,
}

struct Stats {
    last_paint: Option<Instant>,
    frames: u32,
    intervals: Vec<u128>,
    prepaint_us: Vec<u128>,
    paint_us: Vec<u128>,
}

impl Stats {
    fn record(&mut self, prepaint: u128, paint: u128) {
        let now = Instant::now();
        if let Some(last) = self.last_paint {
            self.intervals.push(now.duration_since(last).as_micros());
        }
        self.last_paint = Some(now);
        self.prepaint_us.push(prepaint);
        self.paint_us.push(paint);
        self.frames += 1;
        if self.frames.is_multiple_of(120) {
            println!(
                "frame {:>5}  interval p50 {:>6.1} ms  p95 {:>6.1} ms | prepaint p50 {:>5.1} ms | paint p50 {:>5.1} ms",
                self.frames,
                percentile(&self.intervals, 50) / 1000.0,
                percentile(&self.intervals, 95) / 1000.0,
                percentile(&self.prepaint_us, 50) / 1000.0,
                percentile(&self.paint_us, 50) / 1000.0,
            );
            self.intervals.clear();
            self.prepaint_us.clear();
            self.paint_us.clear();
        }
    }
}

fn percentile(values: &[u128], percent: usize) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let index = (sorted.len() - 1) * percent / 100;
    sorted[index] as f64
}

struct Spike {
    segments: Vec<([f32; 3], [f32; 3])>,
    faces: Vec<([f32; 3], f32, Rgba)>,
    angle: f32,
    spins: bool,
    stats: Rc<RefCell<Stats>>,
}

fn rotate(point: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    let x = point[0] * c - point[2] * s;
    let z = point[0] * s + point[2] * c;
    let (s, c) = (angle * 0.7).sin_cos();
    [x, point[1] * c - z * s, point[1] * s + z * c]
}

fn project(position: [f32; 3], bounds: Bounds<Pixels>) -> Point<Pixels> {
    let depth = position[2] + DISTANCE;
    let scale = FOCAL / depth.max(0.05);
    gpui_kit::point(
        bounds.origin.x + bounds.size.width / 2.0 + px(position[0] * scale),
        bounds.origin.y + bounds.size.height / 2.0 - px(position[1] * scale),
    )
}

fn build(index: usize) -> Spike {
    // A wireframe lattice: the shape a real body's edges make, at the density a
    // mid-size part reaches.
    let mut segments = Vec::with_capacity(index);
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32
    };
    while segments.len() < index {
        let anchor = [
            random() * 4.0 - 2.0,
            random() * 3.0 - 1.5,
            random() * 4.0 - 2.0,
        ];
        let length = 0.05 + random() * 0.3;
        let axis = (random() * 3.0) as usize;
        let mut end = anchor;
        end[axis] += length;
        segments.push((anchor, end));
    }

    let faces = (0..std::env::var("CADIO_SPIKE_FACES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(200))
        .map(|_| {
            let anchor = [
                random() * 4.0 - 2.0,
                random() * 3.0 - 1.5,
                random() * 4.0 - 2.0,
            ];
            let tone = 0.35 + random() * 0.4;
            let colour = Rgba {
                r: tone * 0.4,
                g: tone * 0.6,
                b: tone,
                a: 0.55,
            };
            (anchor, 0.05 + random() * 0.25, colour)
        })
        .collect();

    Spike {
        segments,
        faces,
        angle: 0.0,
        spins: std::env::var("CADIO_SPIKE_STILL").is_err(),
        stats: Rc::new(RefCell::new(Stats {
            last_paint: None,
            frames: 0,
            intervals: Vec::new(),
            prepaint_us: Vec::new(),
            paint_us: Vec::new(),
        })),
    }
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if self.spins {
            self.angle += 0.01;
            window.request_animation_frame();
        }

        let angle = self.angle;
        let segments = Rc::new(self.segments.clone());
        let faces = Rc::new(self.faces.clone());
        let stats = self.stats.clone();

        div()
            .size_full()
            .bg(rgb(0x14161a))
            .child(
                canvas(
                    move |bounds, _window, _cx| {
                        let started = Instant::now();
                        let mut projected = Vec::with_capacity(segments.len());
                        for (from, to) in segments.iter() {
                            projected.push((
                                project(rotate(*from, angle), bounds),
                                project(rotate(*to, angle), bounds),
                            ));
                        }
                        let quads: Vec<(Bounds<Pixels>, Rgba)> = faces
                            .iter()
                            .map(|(anchor, extent, colour)| {
                                let centre = project(rotate(*anchor, angle), bounds);
                                let half = px(extent * FOCAL / (anchor[2] + DISTANCE));
                                (
                                    Bounds::new(
                                        point(centre.x - half, centre.y - half),
                                        gpui_kit::size(half * 2.0, half * 2.0),
                                    ),
                                    *colour,
                                )
                            })
                            .collect();
                        (
                            Frame {
                                segments: projected,
                                faces: quads,
                            },
                            started.elapsed().as_micros(),
                        )
                    },
                    move |bounds, (frame, prepaint_us), window, _cx| {
                        let started = Instant::now();
                        let sheet = rgb(0x14161a);
                        window.paint_quad(fill(bounds, sheet));
                        for (quad, colour) in frame.faces.iter() {
                            window.paint_quad(fill(*quad, *colour));
                        }
                        let mut path = PathBuilder::stroke(px(1.));
                        for (from, to) in frame.segments.iter() {
                            path.move_to(*from);
                            path.line_to(*to);
                        }
                        if let Ok(path) = path.build() {
                            window.paint_path(path, rgb(0x6f8fb8));
                        }
                        stats
                            .borrow_mut()
                            .record(prepaint_us, started.elapsed().as_micros());
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.))
                    .left(px(16.))
                    .rounded(px(10.))
                    .bg(rgb(0x1f2330))
                    .border_1()
                    .border_color(rgb(0x2c3242))
                    .px_4()
                    .py_3()
                    .text_size(px(13.))
                    .text_color(rgb(0xdde3ec))
                    .child(format!(
                        "{} segments · {} faces · popover over the sheet",
                        self.segments.len(),
                        self.faces.len()
                    )),
            )
    }
}

fn main() {
    let segments: usize = std::env::var("CADIO_SPIKE_SEGMENTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(10_000);

    println!("viewport spike: {segments} segments");
    gpui_kit::application().run(move |cx: &mut App| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(60.), px(60.)),
                size(px(1500.), px(950.)),
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_window, cx| cx.new(|_cx| build(segments)))
            .expect("the spike window opens");
        cx.activate(true);
    });
}
