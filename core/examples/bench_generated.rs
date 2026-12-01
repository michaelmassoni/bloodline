//! Builds a large random tree and times layout with and without labels:
//! `cargo run --release -p bloodline-core --example bench_generated -- 5000`
use bloodline_core::edit::{Clock, Editor, IdSource, Relative};
use bloodline_core::layout::{LayoutOptions, layout};
use bloodline_core::model::{Gender, Timestamp};
use std::time::Instant;
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}
fn main() {
    let target: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5000);
    let mut rng = Lcg(7);
    let (mut e, me) = Editor::new_tree(
        "Big",
        IdSource::Sequential(0),
        Clock::Stepping(Timestamp::from_millis(0)),
    );
    let mut people = vec![me];
    let t = Instant::now();
    while people.len() < target {
        let who = people[rng.next(people.len())];
        let g = [Some(Gender::Female), Some(Gender::Male)][rng.next(2)];
        let r = match rng.next(6) {
            0 | 1 => Relative::Parent,
            2 => Relative::Partner { current: true },
            3 | 4 => Relative::Child {
                with: e
                    .tree()
                    .partnerships_of(who)
                    .first()
                    .and_then(|(_, p)| p.other(who)),
            },
            _ => Relative::Sibling,
        };
        if let Ok(id) = e.add_relative(who, r, g) {
            people.push(id);
        }
    }
    println!(
        "built {} people in {:.0} ms",
        people.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    let tree = e.tree();
    for labels in [false, true] {
        let opts = LayoutOptions {
            show_labels: labels,
            ..LayoutOptions::default()
        };
        let t = Instant::now();
        let mut worst = 0.0f64;
        for &p in people.iter().step_by(people.len() / 30) {
            let s = Instant::now();
            let _ = layout(tree, p, &opts);
            worst = worst.max(s.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "labels={labels}: avg {:.1} ms, worst {:.1} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 31.0,
            worst
        );
    }
}
