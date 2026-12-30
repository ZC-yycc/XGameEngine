"""独立检查玩家目录的布局和索引。内容摘要与发布者签名仍由 Rust 验证。"""
import json
import struct


def read_game(folder, name):
    exe = folder / (name + ".exe")
    pak = folder / (name + ".xgpak")
    if set(folder.iterdir()) != {exe, pak} or not all(
            p.is_file() and not p.is_symlink() for p in (exe, pak)):
        raise ValueError(f"玩家目录应只有 {exe.name} 和 {pak.name}")
    with pak.open("rb") as stream:
        magic, size, _, _ = struct.unpack("<8sQ64s64s", stream.read(144))
        if magic != b"XGPAK\0\x01\0" or size > 64 * 1024 * 1024:
            raise ValueError("资源包版本或索引长度错误")
        index = json.loads(stream.read(size))
        manifest = index["manifest"]
        offset = stream.tell()
        entries = {}
        for item in manifest["files"]:
            path, length = item["path"], item["size"]
            if path in entries or length < 0:
                raise ValueError(f"包内文件条目异常 {path}")
            entries[path] = (offset, length)
            offset += length
        if index["name"] != name or offset != pak.stat().st_size:
            raise ValueError("资源包名称或长度错误")
    return dict(name=name, version=index["version"], notices=index["notices"],
                game_id=manifest["runtime"]["game_id"], package=manifest["signature"],
                entry=manifest["content"]["scene_catalog"]["entry_scene"], files=entries)
