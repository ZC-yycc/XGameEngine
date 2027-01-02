//! 离线核对实窗片元。参数一为法线及点积附件，参数二为同姿态视线附件。
//! 全图使用双精度参考，观察点另由 coast_dot.py 按原始位型做有理数核对。
#![forbid(unsafe_code)]

use std::env;
use std::fs;

#[derive(Default)]
struct Error {
    same: usize,
    nearest: usize,
    max: f64,
    squared: f64,
}

impl Error {
    fn record(&mut self, actual: f32, gpu: f32, ideal: f64) {
        let delta = f64::from(actual) - ideal;
        self.same += usize::from(actual.to_bits() == gpu.to_bits());
        self.nearest += usize::from(actual.to_bits() == (ideal as f32).to_bits());
        self.max = self.max.max(delta.abs());
        self.squared += delta * delta;
    }
}

fn add(u: f32, v: f32, acc: f32, fused: bool) -> f32 {
    if fused {
        u.mul_add(v, acc)
    } else {
        u * v + acc
    }
}

fn vector(data: &[u8]) -> [f32; 3] {
    std::array::from_fn(|i| f32::from_le_bytes(data[4 * i..][..4].try_into().unwrap()))
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    assert!((2..=3).contains(&args.len()));
    let normals = fs::read(&args[0]).unwrap();
    let views = fs::read(&args[1]).unwrap();
    assert_eq!(normals.len(), 1280 * 720 * 16);
    assert_eq!(normals.len(), views.len());
    // 可选第三份为上轮同姿态的点积和蓝色附件，仅用于跨进程数值对照。
    let other = args.get(2).map(|file| fs::read(file).unwrap());
    if let Some(raw) = &other {
        assert_eq!(raw.len(), normals.len() / 2);
    }
    let mut count = 0;
    let mut results: [Error; 25] = std::array::from_fn(|_| Error::default());
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for (i, (surface, eye)) in normals
        .chunks_exact(16)
        .zip(views.chunks_exact(16))
        .enumerate()
    {
        let bits = other
            .as_ref()
            .map_or(&surface[12..], |raw| &raw[i * 8..i * 8 + 4]);
        if surface == [0; 16] {
            assert_eq!(eye, [0; 16]);
            assert_eq!(bits, [0; 4]);
            continue;
        }
        let n = vector(surface);
        let v = vector(&eye[4..]);
        let dot = f32::from_le_bytes(bits.try_into().unwrap());
        for vec in [n, v] {
            let len = vec.iter().map(|x| x * x).sum::<f32>();
            assert!((len - 1.).abs() < 1e-5);
        }
        let min = 1e-4f32;
        let ideal = (0..3)
            .map(|i| f64::from(n[i]) * f64::from(v[i]))
            .sum::<f64>()
            .max(f64::from(min));
        assert!((min..=1.00001).contains(&dot));
        count += 1;
        results[24].record(dot, dot, ideal);
        for (i, &[a, b, c]) in orders.iter().enumerate() {
            for j in 0..4 {
                let partial = add(n[b], v[b], n[a] * v[a], j & 2 != 0);
                let trial = add(n[c], v[c], partial, j & 1 != 0).max(min);
                results[4 * i + j].record(trial, dot, ideal);
            }
        }
    }
    assert!(count > 0);
    for (i, error) in results.iter().enumerate() {
        let name = if i == 24 {
            "gpu".to_string()
        } else {
            let order = orders[i / 4].map(|k| ["x", "y", "z"][k]).join("");
            format!("{order}-{}", ["rr", "rf", "fr", "ff"][i % 4])
        };
        println!(
            "{name} {count} {} {} {} {}",
            error.same,
            error.nearest,
            error.max,
            (error.squared / f64::from(count)).sqrt()
        );
    }
}
