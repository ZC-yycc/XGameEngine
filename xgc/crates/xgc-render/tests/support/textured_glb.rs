//! S5 流式遍历与 M5 批量导入共用同一份真实 GLB。每个分区有独立的纹理内容。

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;

pub(super) fn model(zone: usize) -> String {
    format!("zone-{zone:03}.glb")
}

// PNG 用无压缩 DEFLATE 保存真实 RGBA8：盘上体量来自逐像素数据，导入后整张上传。
const CRC32: [u32; 256] = {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb8_8320
            };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
};

fn png_chunk(output: &mut Vec<u8>, kind: &[u8; 4], bytes: &[u8]) {
    output.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    let start = output.len();
    output.extend_from_slice(kind);
    output.extend_from_slice(bytes);
    let crc = output[start..].iter().fold(u32::MAX, |crc, &byte| {
        (crc >> 8) ^ CRC32[((crc ^ u32::from(byte)) & 255) as usize]
    });
    output.extend_from_slice(&(!crc).to_be_bytes());
}

const DEFLATE_BLOCK: usize = u16::MAX as usize;

fn png_size(edge: usize) -> usize {
    let scanlines = edge * (edge * 4 + 1);
    63 + scanlines + scanlines.div_ceil(DEFLATE_BLOCK) * 5
}

fn texture_png(edge: usize, zone: usize) -> Vec<u8> {
    let mut rows = Vec::with_capacity(edge * (edge * 4 + 1));
    let red = 50 + (zone % 4) as u8 * 52;
    let green = 50 + (zone / 4 % 4) as u8 * 52;
    let blue = 48 + (zone / 16) as u8 * 24;
    for y in 0..edge {
        rows.push(0); // PNG Filter None。
        for x in 0..edge {
            let shade = ((x ^ y ^ (x * y)) & 7) as u8;
            rows.extend_from_slice(&[red + shade, green + shade, blue + shade, 255]);
        }
    }
    let mut zlib = Vec::with_capacity(rows.len() + rows.len().div_ceil(DEFLATE_BLOCK) * 5 + 6);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let blocks = rows.chunks(DEFLATE_BLOCK);
    let block_count = blocks.len();
    for (index, block) in blocks.enumerate() {
        let len = block.len() as u16;
        zlib.push(u8::from(index + 1 == block_count));
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in &rows {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut png = Vec::with_capacity(png_size(edge));
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0; 13];
    let side = (edge as u32).to_be_bytes();
    ihdr[..4].copy_from_slice(&side);
    ihdr[4..8].copy_from_slice(&side);
    ihdr[8..10].copy_from_slice(&[8, 6]);
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"IDAT", &zlib);
    png_chunk(&mut png, b"IEND", &[]);
    assert_eq!(png.len(), png_size(edge));
    png
}

const QUAD_BYTES: usize = 92;

fn glb_prefix(edge: usize) -> (Vec<u8>, usize) {
    // 视距内正对相机时四边形覆盖探针像素，UV 取满整张贴图。
    let png_bytes = png_size(edge);
    let bin_bytes = QUAD_BYTES + png_bytes.next_multiple_of(4);
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
    "buffers":[{{"byteLength":{bin_bytes}}}],"bufferViews":[{{"buffer":0,"byteLength":48}},
    {{"buffer":0,"byteOffset":48,"byteLength":32}},{{"buffer":0,"byteOffset":80,"byteLength":12}},
    {{"buffer":0,"byteOffset":{QUAD_BYTES},"byteLength":{png_bytes}}}],
    "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-5,-3,0],"max":[5,3,0]}},
    {{"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"}},{{"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}}],
    "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
    "materials":[{{"pbrMetallicRoughness":{{"metallicFactor":0,"baseColorTexture":{{"index":0}}}}}}],
    "textures":[{{"source":0}}],"images":[{{"bufferView":3,"mimeType":"image/png"}}]}}"#
    )
    .into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    let file_bytes = 28 + json.len() + bin_bytes;
    let mut prefix = Vec::with_capacity(28 + json.len() + QUAD_BYTES);
    prefix.extend_from_slice(b"glTF");
    prefix.extend_from_slice(&2_u32.to_le_bytes());
    prefix.extend_from_slice(&(file_bytes as u32).to_le_bytes());
    prefix.extend_from_slice(&(json.len() as u32).to_le_bytes());
    prefix.extend_from_slice(b"JSON");
    prefix.extend_from_slice(&json);
    prefix.extend_from_slice(&(bin_bytes as u32).to_le_bytes());
    prefix.extend_from_slice(b"BIN\0");
    for value in [
        -5.0_f32, -3.0, 0.0, 5.0, -3.0, 0.0, 5.0, 3.0, 0.0, -5.0, 3.0, 0.0,
    ] {
        prefix.extend_from_slice(&value.to_le_bytes());
    }
    for value in [0.0_f32, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0] {
        prefix.extend_from_slice(&value.to_le_bytes());
    }
    for index in [0_u16, 1, 2, 0, 2, 3] {
        prefix.extend_from_slice(&index.to_le_bytes());
    }
    (prefix, file_bytes)
}

pub(super) fn write_models(root: &Path, zones: usize, edge: usize) {
    let (prefix, file_bytes) = glb_prefix(edge);
    for zone in 0..zones {
        let png = texture_png(edge, zone);
        let padding = file_bytes - prefix.len() - png.len();
        let mut out = BufWriter::new(File::create_new(root.join(model(zone))).unwrap());
        out.write_all(&prefix).unwrap();
        out.write_all(&png).unwrap();
        out.write_all(&[0; 3][..padding]).unwrap();
        out.flush().unwrap();
    }
}

pub(super) fn verify_models(root: &Path, zones: usize, edge: usize) -> u64 {
    let (prefix, file_bytes) = glb_prefix(edge);
    let mut header = vec![0; prefix.len() + 29];
    let side = (edge as u32).to_be_bytes();
    let mut disk_bytes = 0;
    for zone in 0..zones {
        // 只核对 GLB 结构和 PNG 尺寸，不把整个模型读入文件系统缓存。
        let mut file = File::open(root.join(model(zone))).unwrap();
        let bytes = file.metadata().unwrap().len();
        assert_eq!(bytes, file_bytes as u64);
        file.read_exact(&mut header).unwrap();
        let (glb, png) = header.split_at(prefix.len());
        assert_eq!(glb, prefix.as_slice());
        assert_eq!(&png[..16], b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR");
        assert_eq!(png[16..20], side);
        assert_eq!(png[20..24], side);
        assert_eq!(png[24..29], [8, 6, 0, 0, 0]);
        disk_bytes += bytes;
    }
    disk_bytes
}
