//! Workload benchmark: `cargo run --release -p mathres-core --example bench [records]`.
//! With a second argument, only writes the synthetic project to that new directory.
//! Creates a temporary project with N records, about 5N dependency edges and N/3 proofs.

use mathres_core::context::{generate, Options};
use mathres_core::*;
use std::fs;
use std::time::Instant;

fn time<T>(what: &str, runs: u32, mut f: impl FnMut() -> T) -> T {
    let mut worst = 0f64;
    let t = Instant::now();
    let mut last = None;
    for _ in 0..runs {
        let s = Instant::now();
        last = Some(f());
        worst = worst.max(s.elapsed().as_secs_f64());
    }
    println!("{what:<52}{:>10.2} ms avg {:>10.2} ms max", t.elapsed().as_secs_f64() * 1e3 / runs as f64, worst * 1e3);
    last.expect("at least one run")
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10_000);
    let dir = std::env::temp_dir().join(format!("mathres-bench-{}", std::process::id()));
    std::env::set_var("MATHRES_CONFIG_DIR", dir.join("config"));
    let keep = std::env::args().nth(2).map(std::path::PathBuf::from);
    let (p, _) = Project::init(&keep.clone().unwrap_or_else(|| dir.join("p")), "bench", "").expect("init");
    // Small deterministic generator, so runs are comparable.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = |m: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % m.max(1) as u64) as usize
    };
    let edges = std::cell::Cell::new(0);
    let mut body = |i: usize, title: &str| {
        let mut deps: Vec<String> = (0..5.min(i)).map(|_| format!("\"n{}\"", i - 1 - rnd(i.min(400)))).collect();
        deps.sort();
        deps.dedup();
        edges.set(edges.get() + deps.len());
        let st = ["proved", "proved", "proved", "open", "conditional"][rnd(5)];
        format!(r#"{{"id":"n{i}","type":"lemma","title":"{title} {i}","statement":"For all $x \\in X_{{{i}}}$ we have $\\|f(x)\\| \\le C_{{{i}}} \\|x\\|^2$ and more descriptive text.","math_status":"{st}","depends_on":[{}],"area":"area{}/sub{}"}}"#, deps.join(","), i % 12, i % 5)
    };
    for i in 0..n {
        fs::write(p.root.join(format!(".mathres/nodes/n{i}.json")), body(i, "Estimate")).expect("write");
        if i % 3 == 0 {
            let text = format!("# Proof\n\nUses [[n{}]].\n\n{}", i / 2, "Then $$\\int_0^1 f = 0$$ by the previous bound.\n\n".repeat(20));
            fs::write(p.root.join(format!(".mathres/proofs/n{i}.md")), text).expect("write");
        }
    }
    if keep.is_some() {
        return;
    }
    println!("{n} records, {} dependency edges, {} proofs\n", edges.get(), n.div_ceil(3));
    let mut ix = time("open: scan, parse and index everything", 3, || Index::load(&p));
    let an = time("full dependency analysis", 10, || Analysis::build(&ix));
    time("validate all records", 5, || validate::validate(&p, &ix, &an));
    time("statistics", 10, || insight::stats(&ix, &an));
    time("obligations view", 3, || insight::obligations(&p.manifest, &ix, &an));
    time("full-text search", 20, || search::search(&ix, &an, &search::Query::parse("type:lemma estimate 99"), 200));
    let last = format!("n{}", n - 1);
    time("obligation frontier of one target", 5, || an.frontier(&last));
    let _ = time("context handoff, depth 2", 5, || generate(&p, &ix, &an, &Options { focus: vec![last.clone()], depth: 2, ..Default::default() }, false));
    let key = lean::machine_key();
    let mut i = 0;
    time("external edit: parse + apply one file", 100, || {
        i += 97;
        let id = i % n;
        let rel = format!(".mathres/nodes/n{id}.json");
        fs::write(p.root.join(&rel), body(id, "Edited")).expect("write");
        ix.apply(index::parse_file(&p, &key, &rel).into_iter().collect())
    });
    time("snapshot for journal/checkpoint", 3, || snapshot::Snapshot::take(&ix));
    let _ = fs::remove_dir_all(&dir);
}
