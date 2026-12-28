"""在锁版 Vulkan 后端接入显示帧号。其他采集模式不启用扩展，也不改变锁版 HAL。"""

from patch_painter import once


def patch_display_app(source):
    # 只在程序入口选择一次计数。采集端与交换链独立计数会在读回时相互等待。
    source = once(source, '''    let samples = 30;
    let timed = match mode.to_str() {
        Some("timestamps") => true,
        Some("control" | "actions") => false,
        _ => panic!("XGC_S6_WINDOW_MODE 应为 control、actions 或 timestamps"),
    };''', '''    let samples = match mode.to_str() {
        Some("continuous") => 60,
        Some("display" | "mailbox") => 30,
        _ => panic!("显示验收需要 display、mailbox 或 continuous"),
    };
    wgpu::hal::vulkan::xgc_display::set_samples(samples);
    let timed = true;''')
    # 只有 Mailbox 对照偏离生产选项。连续提交只改变读回时机。
    options = "    let mut options = super::native_options();"
    return once(source, options, options + '''
    if mode == "mailbox" {
        options.wgpu_options.present_mode = wgpu::PresentMode::Mailbox;
    }''')


def patch_display(edits, vendored, source):
    edits["Cargo.toml"] += 'wgpu-hal = { path = "vendor/wgpu-hal" }\n'
    app = "crates/xgc-editor/src/app/native_s6.rs"
    edits[app] = patch_display_app(edits[app])
    surface = "vendor/eframe/src/xgc_s6_surface.rs"
    edits[surface] = once(edits[surface], "        Some(wgpu::RenderPassTimestampWrites {",
                          """        wgpu::hal::vulkan::xgc_display::arm(self.request.index, self.hwnd);
        Some(wgpu::RenderPassTimestampWrites {""")

    hal = "vendor/wgpu-hal/"
    base = hal + "src/vulkan/"
    edits[base + "xgc_display.rs"] = source

    def change(name, *replacements):
        path = base + name + ".rs"
        original = vendored[path].decode().replace("\r\n", "\n")
        for old, new in replacements:
            original = once(original, old, new)
        edits[path] = original

    # 从 registry 改为本地依赖后 rustc 会检查整个锁版包。声明原有 cfg_aliases，
    # 按当前工具链显式标出借用期，去掉最后一次取值后没有消费者的寄存器自增。
    build = hal + "build.rs"
    edits[build] = once(vendored[build].decode(), "fn main() {", """fn main() {
    for name in ["native", "send_sync", "webgl", "Emscripten", "dx12", "gles", "metal", "vulkan"] {
        println!("cargo:rustc-check-cfg=cfg({name})");
    }""")
    dx12 = hal + "src/dx12/device.rs"
    edits[dx12] = once(vendored[dx12].decode().replace("\r\n", "\n"),
                       "            bind_cbv.register += 1;\n            (Some(parameter_index as u32), Some(binding))",
                       "            (Some(parameter_index as u32), Some(binding))")
    change("instance", ("extensions.push(khr::win32_surface::NAME);",
                        """extensions.push(khr::win32_surface::NAME);
            extensions.push(khr::get_surface_capabilities2::NAME);"""))
    change("adapter",
           ("let enabled_extensions = self.required_device_extensions(features);",
            """let mut enabled_extensions = self.required_device_extensions(features);
        assert!(self.instance.extensions.contains(&khr::get_surface_capabilities2::NAME));
        for ext in super::xgc_display::EXTENSIONS {
            assert!(self.phd_capabilities.supports_extension(ext), "缺少 {ext:?}");
            enabled_extensions.push(ext);
        }"""),
           ("""            unsafe {
                self.instance
                    .raw
                    .create_device(self.raw, &info, None)
                    .map_err(map_err)?
            }""",
            """            super::xgc_display::create_device(&self.instance.raw, self.raw, info)
                .map_err(map_err)?"""))
    change("device",
           ("Iterator<Item = vk::MappedMemoryRange>>", "Iterator<Item = vk::MappedMemoryRange<'_>>>"),
           ("let mut raw_flags = vk::SwapchainCreateFlagsKHR::empty();",
            "let mut raw_flags = super::xgc_display::flags(&self.shared, surface.raw);"),
           ("        Ok(super::Swapchain {\n            raw,",
            """        Ok(super::Swapchain {
            display: super::xgc_display::Display::new(&self.shared, raw, images.len(), &info),
            raw,"""))
    change("mod",
           ("mod instance;", "mod instance;\npub mod xgc_display;"),
           ("struct Swapchain {", "struct Swapchain {\n    display: xgc_display::Display,"),
           ("unsafe { self.swapchain_fn.queue_present(self.raw, &vk_info) }",
            "ssc.display.present(&self.swapchain_fn, self.raw, &ssc.device, ssc.raw, vk_info)"))
