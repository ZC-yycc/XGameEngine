"""最小 MCP stdio 客户端（Python 标准库）。

为什么按字节读写：Windows 下 Python 的文本模式默认编码可能是 cp936，而 MCP 线协议
是 UTF-8 JSON；中文错误回执/实体名一旦按本地编码解码就会炸或乱码。这里统一
用二进制管道 + UTF-8 编解码，并保留原始行供审计对照。
"""

from __future__ import annotations

import json
import subprocess
import time
from pathlib import Path
from typing import Any


class MCPClient:
    def __init__(
        self,
        argv: list[str],
        *,
        cwd: str | Path | None = None,
        env: dict[str, str] | None = None,
        stderr_path: str | Path | None = None,
        wire_path: str | Path | None = None,
        label: str = "client",
    ) -> None:
        self.argv = list(argv)
        self.label = label
        self._wire = None
        self._wire_path = Path(wire_path) if wire_path else None
        if self._wire_path:
            self._wire_path.parent.mkdir(parents=True, exist_ok=True)
            self._wire = open(self._wire_path, "ab")
        stderr = open(stderr_path, "wb") if stderr_path else subprocess.DEVNULL
        self._stderr_file = stderr if stderr_path else None
        self.proc = subprocess.Popen(
            self.argv,
            cwd=str(cwd) if cwd else None,
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=stderr,
            bufsize=0,
        )
        self._next_id = 0
        self.wire_records: list[dict] = []

    def _log(self, direction: str, raw: bytes) -> None:
        rec = {
            "ts_ns": time.time_ns(),
            "mono_ns": time.perf_counter_ns(),
            "dir": direction,
            "raw": raw.decode("utf-8", errors="replace"),
            "label": self.label,
        }
        self.wire_records.append(rec)
        if self._wire:
            self._wire.write((json.dumps(rec, ensure_ascii=False) + "\n").encode("utf-8"))
            self._wire.flush()

    def _write(self, obj: dict) -> bytes:
        raw = (json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
        assert self.proc.stdin is not None
        self.proc.stdin.write(raw)
        self.proc.stdin.flush()
        self._log("c2s", raw)
        return raw

    def _readline(self) -> bytes:
        assert self.proc.stdout is not None
        raw = self.proc.stdout.readline()
        if not raw:
            raise EOFError(f"MCP 连接提前关闭（{self.label}），stderr 见日志")
        self._log("s2c", raw)
        return raw

    def notify(self, method: str, params: dict | None = None) -> None:
        msg: dict[str, Any] = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        self._write(msg)

    def request(self, method: str, params: dict | None = None, *, request_id: Any = None, timeout: float | None = None) -> dict:
        if request_id is None:
            self._next_id += 1
            request_id = self._next_id
        msg: dict[str, Any] = {"jsonrpc": "2.0", "id": request_id, "method": method}
        if params is not None:
            msg["params"] = params
        t0 = time.perf_counter_ns()
        self._write(msg)
        while True:
            raw = self._readline()
            try:
                resp = json.loads(raw.decode("utf-8"))
            except Exception:
                continue  # 非 JSON 行不应当出现；容忍并继续等匹配 id 的响应
            if resp.get("id") == request_id:
                elapsed_ms = (time.perf_counter_ns() - t0) / 1e6
                return {"request_id": request_id, "response": resp, "elapsed_ms": elapsed_ms}
            # 单线程客户端不应收到别的 id；保留在 wire 里但不认领。

    def call_tool(self, name: str, arguments: dict | None = None, *, timeout: float | None = None) -> dict:
        """返回 {request_id, request, response, elapsed_ms, is_error, text, payload}。

        payload 是对 content[0].text 的 JSON 解析（若可解析）；is_error 取 MCP isError。
        """
        args = arguments if arguments is not None else {}
        req = {"name": name, "arguments": args}
        r = self.request("tools/call", req)
        resp = r["response"]
        result = resp.get("result") or {}
        content = result.get("content") or []
        text = content[0].get("text", "") if content else ""
        try:
            payload = json.loads(text)
        except Exception:
            payload = None
        r.update(
            {
                "tool": name,
                "arguments": args,
                "request": req,
                "is_error": bool(result.get("isError")),
                "text": text,
                "payload": payload,
            }
        )
        return r

    def initialize(self) -> dict:
        r = self.request(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "xgc-m1-acceptance", "version": "1"},
            },
        )
        self.notify("notifications/initialized")
        return r

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
        except Exception:
            pass
        try:
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()
            self.proc.wait(timeout=5)
        if self._wire:
            self._wire.close()
        if self._stderr_file:
            self._stderr_file.close()
