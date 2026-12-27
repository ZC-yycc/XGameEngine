"""Windows 实测的程序校验。普通读取与无缓冲读取都须符合本批开始时的摘要。"""

from contextlib import ExitStack, contextmanager
import ctypes
from ctypes import wintypes as win
import hashlib
import json


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@contextmanager
def _locked_digest(image):
    # /J 复制还要再读一次目标文件。直接读原文件，避免引入另一个可能变化的副本。
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    create = kernel.CreateFileW
    create.argtypes = [win.LPCWSTR, win.DWORD, win.DWORD, win.LPVOID, win.DWORD, win.DWORD, win.HANDLE]
    create.restype = win.HANDLE
    read = kernel.ReadFile
    read.argtypes = [win.HANDLE, win.LPVOID, win.DWORD, ctypes.POINTER(win.DWORD), win.LPVOID]
    read.restype = win.BOOL
    close = kernel.CloseHandle
    close.argtypes = [win.HANDLE]
    close.restype = win.BOOL
    # GENERIC_READ、FILE_SHARE_READ、OPEN_EXISTING、FILE_FLAG_NO_BUFFERING。
    # 把句柄持有到进程结束，校验之后不允许另一个进程写入或替换该文件。
    handle = create(str(image), 0x80000000, 1, None, 3, 0x20000000, None)
    if handle == ctypes.c_void_p(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        remaining = image.stat().st_size
        if not remaining:
            raise ValueError("程序文件为空")
        # 地址与请求长度均按 64 KiB 对齐。尾块仍整块请求，只取实际返回的文件字节。
        chunk = 1024 * 1024
        mask = 65536 - 1
        buffer = ctypes.create_string_buffer(chunk + mask)
        address = (ctypes.addressof(buffer) + mask) & ~mask
        size = win.DWORD()
        result = hashlib.sha256()
        while remaining:
            if not read(handle, address, chunk, ctypes.byref(size), None):
                raise ctypes.WinError(ctypes.get_last_error())
            if size.value != min(chunk, remaining):
                raise ValueError("程序无缓冲读取不完整")
            result.update(ctypes.string_at(address, size.value))
            remaining -= size.value
        yield result.hexdigest()
    finally:
        close(handle)


@contextmanager
def checked_image(image, expected, issue):
    observed = {}

    def check(stage):
        try:
            if stage == "launch":
                # 分区 67 的普通读取在无缓冲读取后恢复。第一次读到的差异也必须阻止启动。
                observed["before"] = digest(image)
                observed["unbuffered"] = handles.enter_context(_locked_digest(image))
                observed["after"] = digest(image)
            else:
                observed["exit"] = digest(image)
            if any(value != expected for value in observed.values()):
                raise ValueError("程序摘要不一致")
        except (ValueError, OSError) as error:
            try:
                with issue.open("x", encoding="utf8") as out:
                    json.dump(dict(observed, image=image.name, expected=expected, stage=stage,
                                   error=type(error).__name__), out, indent=2)
                error.add_note(f"程序校验记录 {issue}")
            except OSError as write_error:
                error.add_note(f"不能保存程序校验记录 {write_error}")
            raise

    with ExitStack() as handles:
        check("launch")
        try:
            yield
        except BaseException as failure:
            try:
                check("exit")
            except (ValueError, OSError) as error:
                failure.add_note(f"程序退出后校验失败 {error}")
                for note in error.__notes__:
                    failure.add_note(note)
            raise
        else:
            check("exit")
