//! Times layout and relationship labels for every person in a tree file:
//! `cargo run --release -p bloodline-core --example bench_file -- <file.bloodline>`
use bloodline_core::{
    file,
    layout::{LayoutOptions, layout},
    relationship::Relations,
};
use std::time::Instant;
fn main() {
    let tree = file::open(std::env::args().nth(1).unwrap().as_ref())
        .unwrap()
        .document
        .tree;
    let people: Vec<_> = tree.living_people().map(|(id, _)| *id).collect();
    for labels in [false, true] {
        let opts = LayoutOptions {
            show_labels: labels,
            ..LayoutOptions::default()
        };
        let t = Instant::now();
        let mut worst = (0.0, 0);
        for &p in &people {
            let s = Instant::now();
            let l = layout(&tree, p, &opts);
            let ms = s.elapsed().as_secs_f64() * 1000.0;
            if ms > worst.0 {
                worst = (ms, l.boxes.len());
            }
        }
        println!(
            "labels={labels}: {} layouts, avg {:.2} ms, worst {:.2} ms ({} boxes)",
            people.len(),
            t.elapsed().as_secs_f64() * 1000.0 / people.len() as f64,
            worst.0,
            worst.1
        );
    }
    let me = tree.perspective().unwrap();
    let t = Instant::now();
    let r = Relations::new(&tree, me);
    for &p in &people {
        let _ = r.describe(p);
    }
    println!(
        "all {} labels from me: {:.2} ms",
        people.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );
}
