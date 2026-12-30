"""从本次启动的测试进程截取游戏客户区，避免采集桌面和其他窗口。"""
import ctypes as C
from ctypes import wintypes as W

from PIL import Image
from verify import U, require


def capture_client(hwnd, guard, path, box=None):
    """直接向本次启动的进程请求完整客户区，桌面被遮挡时也不读取其他窗口。"""
    guard()
    bounds = W.RECT()
    require(U.GetClientRect(hwnd, C.byref(bounds)), "无法读取客户区")
    w, h = bounds.right, bounds.bottom
    gdi = C.WinDLL("gdi32")
    U.GetDC.restype = gdi.CreateCompatibleDC.restype = W.HDC
    gdi.CreateCompatibleBitmap.restype = gdi.SelectObject.restype = W.HANDLE
    U.GetDC.argtypes = [W.HWND]
    U.ReleaseDC.argtypes = [W.HWND, W.HDC]
    U.PrintWindow.argtypes = [W.HWND, W.HDC, W.UINT]
    gdi.CreateCompatibleDC.argtypes = [W.HDC]
    gdi.CreateCompatibleBitmap.argtypes = [W.HDC, C.c_int, C.c_int]
    gdi.SelectObject.argtypes = [W.HDC, W.HANDLE]
    gdi.GetBitmapBits.argtypes = [W.HANDLE, W.LONG, C.c_void_p]
    gdi.DeleteObject.argtypes = [W.HANDLE]
    gdi.DeleteDC.argtypes = [W.HDC]
    source = U.GetDC(hwnd)
    dc = gdi.CreateCompatibleDC(source)
    bitmap = gdi.CreateCompatibleBitmap(source, w, h)
    original = gdi.SelectObject(dc, bitmap)
    try:
        pixels = C.create_string_buffer(w * h * 4)
        require(U.PrintWindow(hwnd, dc, 3), "系统不支持完整客户区截图")
        require(gdi.GetBitmapBits(bitmap, len(pixels), pixels) == len(pixels), "读取截图失败")
        image = Image.frombytes("RGB", (w, h), pixels.raw, "raw", "BGRX")
        require(image.getcolors(64) is None, "截图没有呈现游戏内容")
        if box:
            l, t, r, b = box
            require(0 <= l < r <= w and 0 <= t < b <= h, "截图区域越过客户区")
            image = image.crop(box)
        image.save(path)
    finally:
        gdi.SelectObject(dc, original)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(dc)
        U.ReleaseDC(hwnd, source)
