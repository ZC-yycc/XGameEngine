//! 三关从海面、峡谷到站场。目标实体既是美术标记，也是玩法脚本的世界坐标来源。

use crate::author::{AuthoredScene, Color};

#[derive(Clone, Copy)]
pub struct Stage {
    pub file: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub controls: &'static str,
    pub start_height: f32,
    pub accent: Color,
    pub light: [f32; 3],
    pub ambient: [f32; 3],
    pub build: fn(&mut AuthoredScene<'_>),
}

const TIDE: f32 = 4.0;
const SKY: f32 = 10.0;
const RELAY: f32 = 3.0;
const AMBER: Color = [0.94, 0.48, 0.055, 1.0];
const TEAL: Color = [0.065, 0.71, 0.64, 1.0];
const IVORY: Color = [0.59, 0.78, 0.83, 1.0];
const STEEL: Color = [0.085, 0.152, 0.214, 1.0];

pub const STAGES: [Stage; 3] = [
    Stage {
        file: "tidewalk",
        title: "01   潮汐栈道",
        hint: "沿栈道转弯，依次穿过亮起的潮标",
        controls: "WASD 移动   Space 跳跃   R 返回检查点",
        start_height: TIDE,
        accent: [0.26, 0.88, 0.78, 1.0],
        light: [1.0, 0.92, 0.77],
        ambient: [0.21, 0.29, 0.34],
        build: tidewalk,
    },
    Stage {
        file: "skybridge",
        title: "02   云桥峡谷",
        hint: "在橙色起跳线上按空格，越过断桥",
        controls: "WASD 移动   Space 跳跃   R 返回检查点",
        start_height: SKY,
        accent: [1.0, 0.64, 0.23, 1.0],
        light: [1.0, 0.78, 0.63],
        ambient: [0.31, 0.23, 0.32],
        build: skybridge,
    },
    Stage {
        file: "relay-yard",
        title: "03   中继站",
        hint: "走近亮起的终端，按 Enter 接通电路",
        controls: "WASD 移动   Enter 接通   R 返回检查点",
        start_height: RELAY,
        accent: [0.65, 0.88, 0.38, 1.0],
        light: [0.8, 0.89, 1.0],
        ambient: [0.22, 0.33, 0.33],
        build: relay_yard,
    },
];

fn tidewalk(scene: &mut AuthoredScene<'_>) {
    let water = [0.035, 0.21, 0.33, 1.0];
    let raft = [0.13, 0.35, 0.38, 1.0];
    let edge = [0.20, 0.56, 0.53, 1.0];
    scene.block("海面", [13.0, -1.8, -417.0], [560.0, 0.3, 1360.0], water);
    let mut z = 0.0;
    for (i, length) in [102.0, 122.0, 110.0, 132.0, 106.0, 130.0, 124.0]
        .into_iter()
        .enumerate()
    {
        let x = if i % 2 == 0 { 0.0 } else { 26.0 };
        let end = z - length;
        let center = (z + end) * 0.5;
        scene.solid(
            format!("潮汐栈道 {}", i + 1),
            [x, TIDE - 0.4, center],
            [8.5, 0.8, length + 10.0],
            raft,
        );
        for side in [-1.0, 1.0] {
            scene.block(
                "防滑边线",
                [x + side * 3.65, TIDE + 0.01, center],
                [0.22, 0.035, length - 5.0],
                edge,
            );
        }
        for offset in [12.0, length * 0.35, length * 0.63, length - 12.0] {
            let cross = z - offset;
            scene.block("横梁", [x, TIDE - 0.9, cross], [12.0, 0.5, 0.8], STEEL);
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            scene.block(
                "浮桩",
                [x + side * 5.5, 1.45, cross],
                [0.9, 6.5, 0.9],
                STEEL,
            );
            scene.block(
                "浮桩灯",
                [x + side * 5.5, 4.8, cross],
                [1.05, 0.32, 1.05],
                TEAL,
            );
            scene.block(
                "甲板横纹",
                [x, TIDE + 0.01, cross],
                [5.8, 0.024, 0.16],
                edge,
            );
        }
        scene.target(x, TIDE, end);
        if i < 6 {
            scene.solid(
                "转角连桥",
                [13.0, TIDE - 0.4, end],
                [26.0, 0.8, 8.6],
                [0.22, 0.37, 0.38, 1.0],
            );
            scene.block(
                "转角标线",
                [13.0, TIDE + 0.015, end - 2.9],
                [22.0, 0.038, 0.20],
                AMBER,
            );
            scene.target(26.0 - x, TIDE, end);
        } else {
            gate(scene, x, TIDE, end - 3.8, TEAL);
        }
        z = end;
    }
}

fn skybridge(scene: &mut AuthoredScene<'_>) {
    let deck = [[0.32, 0.27, 0.34, 1.0], [0.43, 0.32, 0.34, 1.0]];
    scene.block(
        "谷底",
        [0.0, -7.0, -460.0],
        [260.0, 1.0, 1280.0],
        [0.19, 0.13, 0.22, 1.0],
    );
    for (index, z) in [
        -30.0, -130.0, -230.0, -330.0, -430.0, -530.0, -630.0, -730.0, -830.0,
    ]
    .into_iter()
    .enumerate()
    {
        let side = if index % 2 == 0 { -1.0 } else { 1.0 };
        scene.block(
            "岩柱",
            [side * 21.0, -0.5, z],
            [15.0, 18.0, 22.0],
            [0.29, 0.19, 0.24, 1.0],
        );
        scene.block(
            "岩柱断层",
            [side * 22.0, 4.1, z + 4.0],
            [11.0, 12.0, 15.0],
            [0.41, 0.28, 0.3, 1.0],
        );
    }
    let edges = [
        38.0, 94.0, 150.0, 211.0, 273.0, 326.0, 389.0, 448.0, 501.0, 555.0, 615.0, 673.0, 735.0,
        796.0, 851.0, 906.0,
    ];
    let rises = [
        0.0, 0.35, 0.65, 0.35, 0.9, 1.15, 0.75, 0.5, 1.0, 1.2, 1.05, 1.45, 1.15, 1.70, 1.90, 2.15,
    ];
    let widths = [8.4, 7.8, 6.8, 7.2, 6.4, 8.0];
    let gaps = [2.80, 3.25, 3.55, 3.00, 3.40];
    let mut start = -7.0;
    for (i, (edge, rise)) in edges.into_iter().zip(rises).enumerate() {
        let floor = SKY + rise;
        let width = widths[i % widths.len()];
        let mid = -(start + edge) * 0.5;
        scene.solid(
            format!("云桥桥面 {}", i + 1),
            [0.0, floor - 0.44, mid],
            [width, 0.88, edge - start],
            deck[i % 2],
        );
        for side in [-1.0, 1.0] {
            scene.block(
                "峡谷护边",
                [side * (width * 0.5 - 0.25), floor + 0.2, mid],
                [0.24, 0.42, edge - start - 5.0],
                STEEL,
            );
        }
        scene.block(
            "桥墩",
            [0.0, (floor - 7.0) * 0.5, mid],
            [3.6, floor + 7.0, 4.4],
            STEEL,
        );
        if i > 0 {
            scene.block(
                "落脚横线",
                [0.0, floor + 0.022, -start - 1.3],
                [width - 1.0, 0.04, 0.32],
                IVORY,
            );
            scene.target(0.0, floor, -start - 5.0);
        }
        if i + 1 < edges.len() {
            scene.block(
                "橙色起跳线",
                [0.0, floor + 0.025, -edge + 0.80],
                [width - 0.65, 0.05, 0.78],
                AMBER,
            );
            for side in [-1.0, 1.0] {
                scene.block(
                    "断桥灯",
                    [side * (width * 0.5 - 0.6), floor + 0.62, -edge + 1.05],
                    [0.38, 1.24, 0.45],
                    AMBER,
                );
            }
            start = edge + gaps[i % gaps.len()];
        } else {
            scene.target(0.0, floor, -896.0);
            gate(scene, 0.0, floor, -899.8, AMBER);
        }
    }
}

fn relay_yard(scene: &mut AuthoredScene<'_>) {
    let asphalt = [0.13, 0.20, 0.255, 1.0];
    let paint = [0.37, 0.58, 0.40, 1.0];
    scene.solid(
        "站场地坪",
        [0.0, RELAY - 0.48, -266.0],
        [114.0, 0.96, 562.0],
        asphalt,
    );
    scene.block(
        "中轴导线",
        [0.0, RELAY + 0.012, -266.0],
        [0.22, 0.027, 545.0],
        paint,
    );
    for (index, z) in [
        -55.0, -124.0, -180.0, -254.0, -310.0, -380.0, -442.0, -514.0,
    ]
    .into_iter()
    .enumerate()
    {
        let x: f32 = if index % 2 == 0 { 42.0 } else { -42.0 };
        let side = x.signum();
        scene.block(
            "端子连线",
            [x * 0.5, RELAY + 0.018, z],
            [42.0, 0.038, 0.19],
            paint,
        );
        scene.block("终端底座", [x, RELAY + 0.04, z], [5.6, 0.08, 5.0], STEEL);
        scene.solid(
            "终端机柜",
            [x + 4.0 * side, RELAY + 1.45, z],
            [2.6, 2.9, 5.0],
            [0.16, 0.28, 0.27, 1.0],
        );
        scene.block(
            "机柜接缝",
            [x + 3.95 * side, RELAY + 2.95, z],
            [2.8, 0.23, 5.1],
            paint,
        );
        scene.solid(
            "分区隔墙",
            [29.0 * side, RELAY + 1.25, z - 21.0],
            [44.0, 2.5, 1.4],
            STEEL,
        );
        scene.block(
            "隔墙警戒线",
            [29.0 * side, RELAY + 2.55, z - 21.0],
            [44.0, 0.11, 1.5],
            paint,
        );
        for offset in [-5.5, 5.5] {
            scene.block(
                "车道隔离柱",
                [x * 0.25, RELAY + 0.42, z + offset],
                [0.45, 0.84, 0.45],
                IVORY,
            );
            scene.block(
                "端子灯座",
                [x, RELAY + 0.45, z + offset * 0.42],
                [0.65, 0.90, 0.65],
                paint,
            );
        }
        scene.target(x, RELAY, z);
    }
    gate(scene, 0.0, RELAY, -536.0, paint);
    scene.target(0.0, RELAY, -532.0);
}

fn gate(scene: &mut AuthoredScene<'_>, x: f32, floor: f32, z: f32, light: Color) {
    for side in [-1.0, 1.0] {
        scene.block(
            "终点门柱",
            [x + side * 2.6, floor + 1.65, z],
            [0.56, 3.3, 0.65],
            STEEL,
        );
    }
    scene.block("终点门楣", [x, floor + 3.42, z], [5.9, 0.58, 0.72], light);
}
