//! 仅注入 S6 显示验收的 wgpu-hal 23.0.1 副本。设备和交换链沿用生产创建路径。
//! ash 0.38 的头文件早于 VK_EXT_present_timing rev 3 和 VK_KHR_present_id2。
//! 以下 C 布局与函数签名对照 Vulkan-Headers 的 vulkan_core.h，只供 Win64。

use super::DeviceShared;
use ash::{khr, vk};
use std::cell::Cell;
use std::ffi::{c_void, CStr};
use std::mem::size_of;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static SAMPLES: OnceLock<usize> = OnceLock::new();
const QUEUE_END: u32 = 1;
const FIRST_PIXEL_OUT: u32 = 4;
const STAGES: u32 = QUEUE_END | FIRST_PIXEL_OUT;
const STAGE_LOCAL: i32 = 1000208000;

pub(super) const EXTENSIONS: [&CStr; 3] = [
    c"VK_KHR_present_id2",
    c"VK_KHR_calibrated_timestamps",
    c"VK_EXT_present_timing",
];

// VkStructureType + pNext 后均从指针对齐处开始。每次调用仅在栈上串联存活的节点。
#[repr(C)]
struct Node<T> {
    ty: i32,
    next: *const c_void,
    fields: T,
}

impl<T> Node<T> {
    fn new(ty: i32, fields: T) -> Self {
        Self {
            ty,
            next: std::ptr::null(),
            fields,
        }
    }
    fn ptr(&self) -> *const c_void {
        std::ptr::from_ref(self).cast()
    }
}

pub(super) fn create_device(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    mut info: vk::DeviceCreateInfo<'_>,
) -> Result<ash::Device, vk::Result> {
    let mut id = Node::new(1000479002, vk::TRUE);
    id.next = info.p_next;
    // 只打开测量，绝不设目标时刻或改变排队策略。
    let mut timing = Node::new(1000208000, [vk::TRUE, vk::FALSE, vk::FALSE]);
    timing.next = id.ptr();
    info.p_next = timing.ptr();
    // SAFETY: 原设备创建信息和两个新增特性节点在调用结束前一直有效。
    unsafe { instance.create_device(physical, &info, None) }
}

pub(super) fn flags(device: &DeviceShared, surface: vk::SurfaceKHR) -> vk::SwapchainCreateFlagsKHR {
    let instance = &device.instance;
    let api = khr::get_surface_capabilities2::Instance::new(&instance.entry, &instance.raw);
    let mut id = Node::new(1000479000, 0u32);
    let mut timing = Node::new(1000208008, [0u32; 4]);
    timing.next = std::ptr::from_mut(&mut id).cast();
    let mut out = vk::SurfaceCapabilities2KHR {
        p_next: std::ptr::from_mut(&mut timing).cast(),
        ..Default::default()
    };
    let info = vk::PhysicalDeviceSurfaceInfo2KHR::default().surface(surface);
    // SAFETY: 已启用实例扩展，查询当前设备和待创建交换链的同一个表面。
    unsafe {
        api.get_physical_device_surface_capabilities2(device.physical_device, &info, &mut out)
    }
    .expect("查询窗口呈现能力");
    assert_eq!(id.fields, vk::TRUE);
    assert_eq!(timing.fields[0], vk::TRUE);
    assert_eq!(
        timing.fields[3] & STAGES,
        STAGES,
        "驱动不支持首像素输出时间"
    );
    vk::SwapchainCreateFlagsKHR::from_raw(0x40 | 0x200)
}

#[repr(C)]
struct Domains {
    count: u32,
    types: *mut i32,
    ids: *mut u64,
}

#[repr(C)]
struct Query {
    flags: u32,
    swapchain: vk::SwapchainKHR,
}

#[repr(C)]
struct Calibration {
    swapchain: vk::SwapchainKHR,
    stage: u32,
    domain_id: u64,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Stage {
    stage: u32,
    time: u64,
}

#[repr(C)]
struct Past {
    id: u64,
    target: u64,
    count: u32,
    stages: *mut Stage,
    domain: i32,
    domain_id: u64,
    complete: u32,
}

#[repr(C)]
struct Reports {
    properties: u64,
    domains: u64,
    count: u32,
    entries: *mut Node<Past>,
}

#[repr(C)]
struct Timing {
    flags: u32,
    target: u64,
    domain_id: u64,
    queries: u32,
    target_stage: u32,
}

#[repr(C)]
struct List<T> {
    count: u32,
    values: *const T,
}

// 只有核心头文件之外的结构需要自定义布局。避免在其他指针宽度上误用。
const _: () = {
    assert!(cfg!(all(windows, target_pointer_width = "64")));
    assert!(size_of::<Node<Domains>>() == 40);
    assert!(size_of::<Node<Query>>() == 32);
    assert!(size_of::<Node<Calibration>>() == 40);
    assert!(size_of::<Node<Past>>() == 72);
    assert!(size_of::<Node<Reports>>() == 48);
    assert!(size_of::<Node<Timing>>() == 48);
    assert!(size_of::<Node<List<u64>>>() == 32);
    assert!(size_of::<Stage>() == 16);
};

type Resize = unsafe extern "system" fn(vk::Device, vk::SwapchainKHR, u32) -> vk::Result;
type GetDomains =
    unsafe extern "system" fn(vk::Device, vk::SwapchainKHR, *mut Node<Domains>) -> vk::Result;
type GetRefresh = unsafe extern "system" fn(
    vk::Device,
    vk::SwapchainKHR,
    *mut Node<[u64; 2]>,
    *mut u64,
) -> vk::Result;
type GetPast =
    unsafe extern "system" fn(vk::Device, *const Node<Query>, *mut Node<Reports>) -> vk::Result;

#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

fn counter(read: unsafe extern "system" fn(*mut i64) -> i32) -> i64 {
    let mut value = 0;
    // SAFETY: 两个 Win32 函数都只写入一个 LARGE_INTEGER。
    assert_ne!(unsafe { read(&mut value) }, 0);
    value
}

thread_local! {
    static REQUEST: Cell<Option<(u32, isize)>> = const { Cell::new(None) };
}

/// 在创建窗口之前确定整批长度。连续提交时中途读回会重新引入末帧等待。
pub fn set_samples(samples: usize) {
    SAMPLES.set(samples).expect("每个采集进程只运行一批");
}

/// 由根窗口核验生产图元后调用，只有同线程紧随其后的 present 可以消费。
pub fn arm(index: u32, hwnd: isize) {
    assert!(REQUEST.replace(Some((index, hwnd))).is_none());
}

#[derive(Debug)]
struct Anchor {
    before: i64,
    after: i64,
    times: [u64; 4],
    deviation: u64,
}

// GPU 时钟会相对主机漂移。以提交前后的校时点夹住事件，不外推固定偏移。
fn calibrate(
    device: &DeviceShared,
    swapchain: vk::SwapchainKHR,
    domain_id: u64,
    sample: vk::PFN_vkGetCalibratedTimestampsKHR,
) -> Anchor {
    let stage = |stage| {
        Node::new(
            1000208009,
            Calibration {
                swapchain,
                stage,
                domain_id,
            },
        )
    };
    let pixel = stage(FIRST_PIXEL_OUT);
    let queue = stage(QUEUE_END);
    let local = |node: &Node<Calibration>| vk::CalibratedTimestampInfoKHR {
        p_next: node.ptr(),
        time_domain: vk::TimeDomainKHR::from_raw(STAGE_LOCAL),
        ..Default::default()
    };
    let info = [
        vk::CalibratedTimestampInfoKHR::default()
            .time_domain(vk::TimeDomainKHR::QUERY_PERFORMANCE_COUNTER),
        local(&pixel),
        local(&queue),
        vk::CalibratedTimestampInfoKHR::default().time_domain(vk::TimeDomainKHR::DEVICE),
    ];
    let mut times = [0; 4];
    let mut deviation = 0;
    let before = counter(QueryPerformanceCounter);
    // SAFETY: 四个输入和输出一一对应。只有阶段本地时钟出现两次，
    // 两条独立 pNext 分别绑定本交换链的一项已支持阶段。只写栈上数组。
    let status = unsafe {
        sample(
            device.raw.handle(),
            info.len() as u32,
            info.as_ptr(),
            times.as_mut_ptr(),
            &mut deviation,
        )
    };
    let after = counter(QueryPerformanceCounter);
    assert_eq!(status, vk::Result::SUCCESS);
    Anchor {
        before,
        after,
        times,
        deviation,
    }
}

fn refresh_info(device: &DeviceShared, swapchain: vk::SwapchainKHR, point: &str, images: usize) {
    let mut refresh = Node::new(1000208001, [0u64; 2]);
    let mut generation = 0;
    let raw = device.raw.handle();
    // SAFETY: 交换链写锁仍在，按 PFN_vkGetSwapchainTimingPropertiesEXT 的签名
    // 读取 refreshDuration 和 refreshInterval。两者均由驱动填写，零也须保留。
    unsafe {
        let get: GetRefresh = std::mem::transmute(
            device
                .instance
                .raw
                .get_device_proc_addr(raw, c"vkGetSwapchainTimingPropertiesEXT".as_ptr())
                .expect("缺少交换链刷新周期查询"),
        );
        assert_eq!(
            get(raw, swapchain, &mut refresh, &mut generation),
            vk::Result::SUCCESS
        );
    }
    println!("s6 stage_refresh={point} refresh_ns={} interval_ns={} generation={generation} images={images}",
        refresh.fields[0], refresh.fields[1]);
}

impl Anchor {
    fn pixel_clock(&self, domain_id: u64, point: &str) {
        println!("s6 display_sync={point} domain_id={domain_id} before_qpc={} qpc={} pixel_ns={} after_qpc={} deviation_ns={}",
            self.before, self.times[0], self.times[1], self.after, self.deviation);
    }
}

#[derive(Debug)]
pub(super) struct Display {
    samples: usize,
    images: usize,
    mode: vk::PresentModeKHR,
    min_images: u32,
    domain_id: u64,
    get_past: GetPast,
    sample: vk::PFN_vkGetCalibratedTimestampsKHR,
    anchors: Vec<Anchor>,
    frames: Vec<(isize, i64, i64)>,
    read: bool,
}

impl Display {
    pub(super) fn new(
        device: &DeviceShared,
        swapchain: vk::SwapchainKHR,
        images: usize,
        info: &vk::SwapchainCreateInfoKHR<'_>,
    ) -> Self {
        let samples = *SAMPLES.get().expect("创建交换链前须确定采集帧数");
        let raw = device.raw.handle();
        // SAFETY: 扩展已在当前逻辑设备启用。三个入口按同名 Vulkan PFN 签名转换，
        // 函数指针只存放在持有该设备的交换链中，数据指针限同步调用期间有效。
        let get_past: GetPast;
        let mut types = [-1; 16];
        let mut ids = [0; 16];
        let mut out = Node::new(
            1000208002,
            Domains {
                count: types.len() as u32,
                types: types.as_mut_ptr(),
                ids: ids.as_mut_ptr(),
            },
        );
        unsafe {
            let load = |name: &CStr| {
                device
                    .instance
                    .raw
                    .get_device_proc_addr(raw, name.as_ptr())
                    .expect("缺少呈现计时入口")
            };
            let resize: Resize =
                std::mem::transmute(load(c"vkSetSwapchainPresentTimingQueueSizeEXT"));
            let domains: GetDomains =
                std::mem::transmute(load(c"vkGetSwapchainTimeDomainPropertiesEXT"));
            get_past = std::mem::transmute(load(c"vkGetPastPresentationTimingEXT"));
            assert_eq!(resize(raw, swapchain, samples as u32), vk::Result::SUCCESS);
            assert_eq!(domains(raw, swapchain, &mut out), vk::Result::SUCCESS);
        }
        let types = &types[..out.fields.count as usize];
        let i = types
            .iter()
            .position(|&ty| ty == STAGE_LOCAL)
            .expect("没有呈现阶段本地时钟");
        let instance = &device.instance;
        let api = khr::calibrated_timestamps::Instance::new(&instance.entry, &instance.raw);
        // SAFETY: 只查询当前 Vulkan 实例枚举到的物理设备。
        let clocks =
            unsafe { api.get_physical_device_calibrateable_time_domains(device.physical_device) }
                .expect("枚举设备校时能力");
        assert!(clocks.contains(&vk::TimeDomainKHR::QUERY_PERFORMANCE_COUNTER));
        assert!(clocks.contains(&vk::TimeDomainKHR::DEVICE));
        assert!(clocks.contains(&vk::TimeDomainKHR::from_raw(STAGE_LOCAL)));
        let sample = khr::calibrated_timestamps::Device::new(&instance.raw, &device.raw)
            .fp()
            .get_calibrated_timestamps_khr;
        Self {
            samples,
            images,
            mode: info.present_mode,
            min_images: info.min_image_count,
            domain_id: ids[i],
            get_past,
            sample,
            anchors: Vec::with_capacity(2 * samples + 3),
            frames: Vec::with_capacity(samples),
            read: false,
        }
    }

    pub(super) fn present(
        &mut self,
        api: &khr::swapchain::Device,
        queue: vk::Queue,
        device: &DeviceShared,
        swapchain: vk::SwapchainKHR,
        mut info: vk::PresentInfoKHR<'_>,
    ) -> Result<bool, vk::Result> {
        let Some((index, hwnd)) = REQUEST.take() else {
            // 预热和收尾不计样本。收齐后到下一帧才轮询，不能让读回拖长采样帧。
            if self.frames.is_empty() {
                // 只保留最后一次预热，给首帧 GPU 合成时间一个更早的边界。
                self.anchors.clear();
                self.anchors
                    .push(calibrate(device, swapchain, self.domain_id, self.sample));
            } else if !self.read {
                assert_eq!(self.frames.len(), self.samples);
                self.anchors
                    .push(calibrate(device, swapchain, self.domain_id, self.sample));
                self.anchors[0].pixel_clock(self.domain_id, "start");
                self.drain(device.raw.handle(), swapchain);
                let end = calibrate(device, swapchain, self.domain_id, self.sample);
                end.pixel_clock(self.domain_id, "end");
                self.anchors.push(end);
                refresh_info(device, swapchain, "end", self.images);
                for (i, a) in self.anchors.iter().enumerate() {
                    let [qpc, pixel, queue, gpu] = a.times;
                    println!("s6 stage_sync={i} before_qpc={} qpc={qpc} pixel_ns={pixel} queue_ns={queue} gpu_tick={gpu} after_qpc={} deviation_ns={}",
                        a.before, a.after, a.deviation);
                }
                self.read = true;
            }
            // SAFETY: 原封不动转发 HAL 在交换链写锁内准备的提交。
            return unsafe { api.queue_present(queue, &info) };
        };
        assert_eq!(index as usize, self.frames.len());
        assert!(self.frames.len() < self.samples);
        if index == 0 {
            assert_eq!(self.anchors.len(), 1, "缺少原生窗口预热");
            refresh_info(device, swapchain, "start", self.images);
        }
        assert_eq!(info.swapchain_count, 1);
        let id = u64::from(index) + 1;
        let mut ids = Node::new(
            1000479001,
            List {
                count: 1,
                values: std::ptr::from_ref(&id),
            },
        );
        ids.next = info.p_next;
        let timing = Node::new(
            1000208004,
            Timing {
                flags: 0,
                target: 0,
                domain_id: self.domain_id,
                queries: STAGES,
                target_stage: 0,
            },
        );
        let mut list = Node::new(
            1000208003,
            List {
                count: 1,
                values: std::ptr::from_ref(&timing),
            },
        );
        list.next = ids.ptr();
        info.p_next = list.ptr();
        self.anchors
            .push(calibrate(device, swapchain, self.domain_id, self.sample));
        let begin = counter(QueryPerformanceCounter);
        // SAFETY: 单交换链。两个列表各一项，原始信号量、图像索引和 pNext 均保留。
        let result = unsafe { api.queue_present(queue, &info) }?;
        self.frames
            .push((hwnd, begin, counter(QueryPerformanceCounter)));
        self.anchors
            .push(calibrate(device, swapchain, self.domain_id, self.sample));
        assert!(!result, "呈现期间交换链已失配");
        Ok(result)
    }

    fn drain(&self, device: vk::Device, swapchain: vk::SwapchainKHR) {
        let hz = counter(QueryPerformanceFrequency);
        // 在成功创建且实际逐帧提交的同一交换链上核对，平台能力列表只能证明支持。
        println!(
            "s6 vk_present_mode={} min_images={} images={}",
            self.mode.as_raw(),
            self.min_images,
            self.images
        );
        println!(
            "s6 display_clock={} domain_id={} qpc_hz={hz} stages={STAGES}",
            STAGE_LOCAL, self.domain_id
        );
        let query = Node::new(
            1000208005,
            Query {
                flags: 0,
                swapchain,
            },
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        for (index, (hwnd, before, after)) in self.frames.iter().enumerate() {
            let mut stages = [Stage::default(); 2];
            let mut entry = Node::new(
                1000208007,
                Past {
                    id: 0,
                    target: 0,
                    count: 2,
                    stages: stages.as_mut_ptr(),
                    domain: -1,
                    domain_id: 0,
                    complete: 0,
                },
            );
            loop {
                entry.fields.count = 2;
                let mut reports = Node::new(
                    1000208006,
                    Reports {
                        properties: 0,
                        domains: 0,
                        count: 1,
                        entries: &mut entry,
                    },
                );
                // SAFETY: 持有交换链写锁，只读最早一条完整回报，每次留足两个阶段。
                let status = unsafe { (self.get_past)(device, &query, &mut reports) };
                assert!(
                    matches!(status, vk::Result::SUCCESS | vk::Result::INCOMPLETE),
                    "{status:?}"
                );
                if reports.fields.count == 1 {
                    break;
                }
                assert!(Instant::now() < deadline, "显示回报未收齐，缺帧 {index}");
                std::thread::sleep(Duration::from_millis(1));
            }
            let report = entry.fields;
            assert_eq!(report.count, 2);
            assert_eq!(report.target, 0);
            let time = |flag| {
                stages
                    .iter()
                    .find(|s| s.stage == flag)
                    .expect("阶段缺失")
                    .time
            };
            println!("s6 display_frame={index} hwnd={hwnd:#x} present_id={} before_qpc={before} after_qpc={after} domain={} domain_id={} complete={} queue_end={} first_pixel_out={}",
                report.id, report.domain, report.domain_id, report.complete, time(QUEUE_END), time(FIRST_PIXEL_OUT));
        }
    }
}
