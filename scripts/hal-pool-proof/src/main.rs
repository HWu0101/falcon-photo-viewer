use ash::vk;
use std::{
    ffi::CStr,
    io::Write,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
use wgpu_hal::{
    self as hal, vulkan as vkhal, Adapter as _, CommandEncoder as _, Device as _, Instance as _,
    Queue as _,
};
use wgpu_types as wgt;
mod pixels;
use pixels::{Pixels, HEAVY};

const LIGHT: usize = 20;
const TIMEOUT: Duration = Duration::from_secs(5);
static ERRORS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn validation_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _: *mut std::ffi::c_void,
) -> vk::Bool32 {
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        ERRORS.fetch_add(1, Ordering::Relaxed);
    }
    eprintln!(
        "Vulkan {severity:?}: {}",
        CStr::from_ptr((*data).p_message).to_string_lossy()
    );
    vk::FALSE
}

struct Rig {
    device: vkhal::Device,
    queue: vkhal::Queue,
    fence: vkhal::Fence,
    value: u64,
}

impl Rig {
    unsafe fn encoder(&self) -> vkhal::CommandEncoder {
        self.device
            .create_command_encoder(&hal::CommandEncoderDescriptor {
                label: None,
                queue: &self.queue,
            })
            .unwrap()
    }
    unsafe fn submit(&mut self, commands: &[vkhal::CommandBuffer]) {
        self.value += 1;
        let refs = commands.iter().collect::<Vec<_>>();
        self.queue
            .submit(&refs, &[], (&mut self.fence, self.value))
            .unwrap();
    }
    unsafe fn wait(&self) {
        if self.device.wait(&self.fence, self.value, Some(TIMEOUT)) != Ok(true) {
            // Outstanding submissions must never be destroyed during stack unwinding.
            eprintln!("GPU completion failed or exceeded {TIMEOUT:?}");
            std::process::exit(2);
        }
    }
    unsafe fn frame(
        &mut self,
        pixels: &mut Pixels,
        encoder: &mut vkhal::CommandEncoder,
        demand: usize,
        output: Option<&mut std::fs::File>,
    ) -> u128 {
        let mut commands = pixels.record(&self.device, encoder, demand);
        self.submit(&commands);
        self.wait();
        if let Some(file) = output {
            pixels.verify(&self.device, demand, file);
        }
        // Both binaries retain the input Vec allocation until after the clock stops.
        let start = Instant::now();
        encoder.reset_all(commands.drain(..));
        start.elapsed().as_nanos()
    }
}

// A timeline semaphore suspends this queue's submissions at the scheduler. No
// shader or command buffer spins. An independent host thread releases the gate
// on request, or after 50 ms even if submission or retirement were to block.
unsafe fn gated_submit(
    rig: &mut Rig,
    commands: &[vkhal::CommandBuffer],
    retire_other: impl FnOnce(),
) {
    let device = rig.device.raw_device();
    let mut timeline =
        vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
    let gate = device
        .create_semaphore(
            &vk::SemaphoreCreateInfo::default().push_next(&mut timeline),
            None,
        )
        .unwrap();
    let waits = [gate];
    let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
    let values = [1];
    let mut wait_value = vk::TimelineSemaphoreSubmitInfo::default().wait_semaphore_values(&values);
    let packet = vk::SubmitInfo::default()
        .wait_semaphores(&waits)
        .wait_dst_stage_mask(&stages)
        .push_next(&mut wait_value);
    // Prepare everything, including the HAL submission's reference list, before the gate.
    let refs = commands.iter().collect::<Vec<_>>();
    rig.value += 1;
    let (release, receive) = std::sync::mpsc::channel();
    let (before, after, on_request) = std::thread::scope(|scope| {
        let signaller = scope.spawn(move || {
            let requested = receive.recv_timeout(Duration::from_millis(50)).is_ok();
            let signal = vk::SemaphoreSignalInfo::default().semaphore(gate).value(1);
            if device.signal_semaphore(&signal).is_err() {
                std::process::exit(2);
            }
            requested
        });
        device
            .queue_submit(rig.device.raw_queue(), &[packet], vk::Fence::null())
            .unwrap();
        rig.queue
            .submit(&refs, &[], (&mut rig.fence, rig.value))
            .unwrap();
        let before = rig.device.get_fence_value(&rig.fence);
        retire_other();
        let after = rig.device.get_fence_value(&rig.fence);
        let _ = release.send(());
        (before, after, signaller.join().unwrap())
    });
    rig.wait();
    device.destroy_semaphore(gate, None);
    let (before, after) = (before.unwrap(), after.unwrap());
    println!("gated_submit completed_before_reclaim={before} completed_after_reclaim={after} queued={} signalled_on_request={on_request}", rig.value);
    assert!(
        on_request && before < rig.value && after < rig.value,
        "gated submission must stay pending across the independent reset"
    );
}

#[cfg(feature = "census")]
fn counts(
    label: &str,
    pools: usize,
    handles: usize,
    available: usize,
    reclaimed: usize,
    releases: usize,
) {
    let c = vkhal::falcon_diag::census();
    println!("{label} {c:?}");
    assert_eq!(
        (
            c.pools_alive,
            c.buffers_alive,
            c.buffers_free,
            c.handles_reclaimed,
            c.memory_releases
        ),
        (pools, handles, available, reclaimed, releases),
        "{label}"
    );
    assert_eq!(c.buffers_allocated - c.buffers_freed, handles);
    assert_eq!(c.pools_created - c.pools_destroyed, pools);
}
#[cfg(not(feature = "census"))]
fn counts(_: &str, _: usize, _: usize, _: usize, _: usize, _: usize) {}

unsafe fn correctness(rig: &mut Rig, path: &str) {
    let mut file = std::fs::File::create(path).unwrap();
    let mut pixels = Pixels::new(&rig.device);
    // Hold eight real pools. Five stay entirely unused and one alternates.
    let mut pools = (0..8).map(|_| rig.encoder()).collect::<Vec<_>>();
    counts("created", 8, 0, 0, 0, 0);
    rig.frame(&mut pixels, &mut pools[2], HEAVY, Some(&mut file));
    for _ in 0..63 {
        rig.frame(&mut pixels, &mut pools[2], LIGHT, Some(&mut file));
    }
    counts("quiet63", 8, 464, 464, 0, 0);
    let mut ready = pixels.record(&rig.device, &mut pools[2], LIGHT);
    rig.submit(&ready);
    rig.wait();
    pixels.verify(&rig.device, LIGHT, &mut file);
    let mut held = pixels.record(&rig.device, &mut pools[0], HEAVY);
    counts("before_gate", 8, 928, 448, 0, 0);
    gated_submit(rig, &held, || pools[2].reset_all(ready.drain(..)));
    counts("other_reclaimed", 8, 512, 52, 416, 1);
    pixels.verify(&rig.device, HEAVY, &mut file);
    // Keep the first pool's batch after its fence signals while the alternating
    // pool runs. Completion alone has not returned its handles to the free list.
    for _ in 0..4 {
        rig.frame(&mut pixels, &mut pools[1], HEAVY, Some(&mut file));
        rig.frame(&mut pixels, &mut pools[1], LIGHT, Some(&mut file));
    }
    counts("alternating_while_held", 8, 976, 516, 416, 1);
    pools[0].reset_all(held.drain(..));
    counts("retired_held", 8, 976, 976, 416, 1);
    for _ in 0..64 {
        rig.frame(&mut pixels, &mut pools[0], LIGHT, Some(&mut file));
    }
    counts("held_pool_reused", 8, 560, 560, 832, 2);
    for _ in 0..64 {
        rig.frame(&mut pixels, &mut pools[1], LIGHT, Some(&mut file));
    }
    counts("all_reused", 8, 144, 144, 1248, 3);
    for _ in 0..256 {
        rig.frame(&mut pixels, &mut pools[2], LIGHT, Some(&mut file));
    }
    counts("steady", 8, 144, 144, 1248, 3);
    drop(pools);
    counts("destroyed", 0, 0, 0, 1248, 3);
    pixels.destroy(&rig.device);
    file.flush().unwrap();
    println!("verified_rgba_bytes={}", file.metadata().unwrap().len());
}

unsafe fn timing(rig: &mut Rig, path: &str) {
    let mut pixels = Pixels::new(&rig.device);
    let mut encoder = rig.encoder();
    // Collect raw QPC-backed Instant readings in memory; write once afterwards.
    let mut rows = Vec::new();
    for _ in 0..128 {
        rig.frame(&mut pixels, &mut encoder, LIGHT, None);
    }
    for i in 0..1024 {
        rows.push((
            "steady",
            0,
            i,
            rig.frame(&mut pixels, &mut encoder, LIGHT, None),
        ));
    }
    // 257 resets per epoch ensure the previous release's 256-reset cooldown
    // has elapsed at the equivalent release slot of the next epoch.
    for epoch in 0..12 {
        for i in 0..=256 {
            let demand = if i == 0 { HEAVY } else { LIGHT };
            rows.push((
                "epoch",
                epoch,
                i,
                rig.frame(&mut pixels, &mut encoder, demand, None),
            ));
        }
    }
    #[cfg(feature = "census")]
    {
        let c = vkhal::falcon_diag::census();
        assert_eq!((c.memory_releases, c.handles_reclaimed), (12, 12 * 416));
    }
    let mut file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    writeln!(file, "series,epoch,reset,ns").unwrap();
    for (series, epoch, i, ns) in rows {
        writeln!(file, "{series},{epoch},{i},{ns}").unwrap();
    }
    file.flush().unwrap();
    drop(encoder);
    pixels.destroy(&rig.device);
}

fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    assert!(
        args.len() == 3 && matches!(args[1].as_str(), "verify" | "time"),
        "usage: hal-pool-proof verify output.rgba | time samples.csv"
    );
    let validate = args[1] == "verify";
    unsafe {
        let flags = if validate {
            wgt::InstanceFlags::VALIDATION | wgt::InstanceFlags::DEBUG
        } else {
            wgt::InstanceFlags::empty()
        };
        let instance = vkhal::Instance::init(&hal::InstanceDescriptor {
            name: "Falcon headless HAL pool proof",
            flags,
            memory_budget_thresholds: Default::default(),
            backend_options: Default::default(),
            telemetry: None,
            display: None,
        })
        .unwrap();
        let shared = instance.shared_instance();
        let messenger = validate.then(|| {
            let layer = shared
                .entry()
                .enumerate_instance_layer_properties()
                .unwrap()
                .into_iter()
                .find(|layer| {
                    layer.layer_name_as_c_str().unwrap() == c"VK_LAYER_KHRONOS_validation"
                })
                .expect("the validation layer is unavailable");
            println!(
                "layer={} spec={} impl={}",
                layer.layer_name_as_c_str().unwrap().to_string_lossy(),
                layer.spec_version,
                layer.implementation_version
            );
            let ext = ash::ext::debug_utils::Instance::new(shared.entry(), shared.raw_instance());
            let message = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_type(
                    vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                        | vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                        | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
                )
                .message_severity(
                    vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                        | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
                )
                .pfn_user_callback(Some(validation_callback));
            let handle = ext.create_debug_utils_messenger(&message, None).unwrap();
            (ext, handle)
        });
        let exposed = instance
            .enumerate_adapters(None)
            .into_iter()
            .find(|a| a.info.device_type == wgt::DeviceType::DiscreteGpu)
            .expect("requires a discrete Vulkan adapter");
        println!(
            "adapter={:?} validation={} census={}",
            exposed.info,
            validate,
            cfg!(feature = "census")
        );
        let hal::OpenDevice { device, queue } = exposed
            .adapter
            .open(
                wgt::Features::empty(),
                &wgt::Limits::default(),
                &wgt::MemoryHints::default(),
            )
            .unwrap();
        let fence = device.create_fence().unwrap();
        let mut rig = Rig {
            device,
            queue,
            fence,
            value: 0,
        };
        if validate {
            correctness(&mut rig, &args[2]);
        } else {
            timing(&mut rig, &args[2]);
        }
        rig.device.destroy_fence(rig.fence);
        drop(rig.queue);
        drop(rig.device);
        drop(exposed);
        if let Some((ext, handle)) = messenger {
            ext.destroy_debug_utils_messenger(handle, None);
        }
        assert_eq!(
            ERRORS.load(Ordering::Relaxed),
            0,
            "Vulkan validation errors"
        );
        println!(
            "complete validation_errors={}",
            ERRORS.load(Ordering::Relaxed)
        );
    }
}
