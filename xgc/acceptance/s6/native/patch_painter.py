"""最小 egui-wgpu 0.30.0 Painter 接线，仅由隔离生成器导入。"""


def once(text, old, new):
    count = text.count(old)
    if count != 1:
        raise ValueError(f"预期锚点恰好一次，实得 {count}：{old[:100]!r}")
    return text.replace(old, new, 1)


SAMPLE_TYPES = '''/// 实际 swapchain 帧提交与 present 返回后的 S6 记录。
#[derive(Clone, Copy, Debug)]
#[allow(missing_docs)]
pub struct XgcSurfaceSample {
    pub extent: [u32; 2],
    pub format: wgpu::TextureFormat,
    pub sample_count: u32,
    pub present_mode_requested: wgpu::PresentMode,
    pub present_mode_wgpu: wgpu::PresentMode,
    pub acquire_wall: std::time::Duration,
    pub submit_wall: std::time::Duration,
    pub present_wall: std::time::Duration,
}

struct XgcSurfaceProbe<'a> {
    timestamps: Option<wgpu::RenderPassTimestampWrites<'a>>,
    sample: &'a mut Option<XgcSurfaceSample>,
}

'''

PAINTER_BODY = '''    ) -> f32 {
        self.paint_and_update_textures_impl(
            viewport_id, pixels_per_point, clear_color, clipped_primitives, textures_delta,
            capture_data, None,
        )
    }

    /// 原样提交生产图元到根窗口。起止戳接在同一个 egui_render descriptor 上。
    pub fn paint_xgc_surface_frame(
        &mut self,
        viewport_id: ViewportId,
        pixels_per_point: f32,
        clear_color: [f32; 4],
        clipped_primitives: &[epaint::ClippedPrimitive],
        textures_delta: &epaint::textures::TexturesDelta,
        timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> Option<XgcSurfaceSample> {
        let mut sample = None;
        self.paint_and_update_textures_impl(
            viewport_id, pixels_per_point, clear_color, clipped_primitives, textures_delta,
            Vec::new(), Some(XgcSurfaceProbe { timestamps, sample: &mut sample }),
        );
        sample
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_and_update_textures_impl(
        &mut self,
        viewport_id: ViewportId,
        pixels_per_point: f32,
        clear_color: [f32; 4],
        clipped_primitives: &[epaint::ClippedPrimitive],
        textures_delta: &epaint::textures::TexturesDelta,
        capture_data: Vec<UserData>,
        mut xgc: Option<XgcSurfaceProbe<'_>>,
    ) -> f32 {
        profiling::function_scope!();

        let capture = !capture_data.is_empty();'''


def patch_painter(original):
    painter = once(original, "struct SurfaceState {", SAMPLE_TYPES + "struct SurfaceState {")
    painter = once(painter, "    height: u32,\n}", "    height: u32,\n    xgc_present_mode_wgpu: Option<wgpu::PresentMode>,\n}")
    painter = once(painter, "        surface_state: &SurfaceState,", "        surface_state: &mut SurfaceState,")
    painter = once(painter, "            .configure(&render_state.device, &surf_config);", '''            .configure(&render_state.device, &surf_config);

        // 只记录锁定 wgpu-core 的选择顺序。configure 始终接收原请求。
        use wgpu::PresentMode::*;
        let modes = surface_state.surface.get_capabilities(&render_state.adapter).present_modes;
        let order = match surf_config.present_mode {
            AutoVsync => &[FifoRelaxed, Fifo][..],
            AutoNoVsync => &[Immediate, Mailbox, Fifo][..],
            Mailbox => &[Mailbox][..],
            _ => panic!("未覆盖的呈现模式"),
        };
        surface_state.xgc_present_mode_wgpu = order.iter().copied().find(|mode| modes.contains(mode));''')
    painter = once(painter, "                alpha_mode,\n            },", "                alpha_mode,\n                xgc_present_mode_wgpu: None,\n            },")
    painter = once(painter, "    ) -> f32 {\n        profiling::function_scope!();\n\n        let capture = !capture_data.is_empty();", PAINTER_BODY)
    painter = once(painter, "        let Some(surface_state) = self.surfaces.get(&viewport_id) else {", "        let Some(surface_state) = self.surfaces.get_mut(&viewport_id) else {")
    painter = once(painter, "        let output_frame = {\n            profiling::scope!(\"get_current_texture\");", "        let (output_frame, acquire_wall) = {\n            profiling::scope!(\"get_current_texture\");")
    painter = once(painter, '''            vsync_sec += start.elapsed().as_secs_f32();
            output_frame
        };''', '''            let elapsed = start.elapsed();
            vsync_sec += elapsed.as_secs_f32();
            (output_frame, elapsed)
        };''')
    painter = once(painter, "        let mut capture_buffer = None;", '''        let xgc_texture = xgc.as_ref().map(|_| {
            assert_eq!(viewport_id, ViewportId::ROOT);
            assert!(!capture && self.msaa_samples == 1);
            assert!(!output_frame.suboptimal, "S6 swapchain 图像状态为 suboptimal");
            let texture = &output_frame.texture;
            assert!(texture.usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT));
            let extent = [texture.width(), texture.height()];
            assert_eq!(extent, screen_descriptor.size_in_pixels);
            assert_eq!(texture.format(), render_state.target_format);
            assert_eq!(texture.sample_count(), 1);
            (extent, texture.format(), texture.sample_count())
        });
        let mut capture_buffer = None;''')
    painter = once(painter, '''                timestamp_writes: None,
                occlusion_query_set: None,''', '''                timestamp_writes: xgc.as_mut().and_then(|probe| probe.timestamps.take()),
                occlusion_query_set: None,''')
    painter = once(painter, '''        {
            profiling::scope!("Queue::submit");''', '''        let submit_wall = {
            profiling::scope!("Queue::submit");''')
    painter = once(painter, '''                .submit(user_cmd_bufs.into_iter().chain([encoded]));
            vsync_sec += start.elapsed().as_secs_f32();
        };''', '''                .submit(user_cmd_bufs.into_iter().chain([encoded]));
            let elapsed = start.elapsed();
            vsync_sec += elapsed.as_secs_f32();
            elapsed
        };''')
    return once(painter, '''        {
            profiling::scope!("present");
            // wgpu doesn't document where vsync can happen. Maybe here?
            let start = web_time::Instant::now();
            output_frame.present();
            vsync_sec += start.elapsed().as_secs_f32();
        }

        vsync_sec''', '''        let present_wall = {
            profiling::scope!("present");
            // wgpu doesn't document where vsync can happen. Maybe here?
            let start = web_time::Instant::now();
            output_frame.present();
            let elapsed = start.elapsed();
            vsync_sec += elapsed.as_secs_f32();
            elapsed
        };
        if let Some(probe) = xgc {
            let (extent, format, sample_count) = xgc_texture.unwrap();
            *probe.sample = Some(XgcSurfaceSample {
                extent, format, sample_count,
                present_mode_requested: self.configuration.present_mode,
                present_mode_wgpu: surface_state.xgc_present_mode_wgpu.expect("S6 呈现配置"),
                acquire_wall, submit_wall, present_wall,
            });
        }

        vsync_sec''')
