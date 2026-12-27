//! Standalone lab. Neither game mode links this program.
mod check;
use futures_lite::future::block_on;
use kq8_pt_lab::{gpu, scene};
use std::{fs, io::Write, path::Path, process::ExitCode};
use wgpu::{Backends, Features};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const ROOT: &str = "kq8-artifacts";
const RAYS: Features = Features::EXPERIMENTAL_RAY_QUERY;
const SAMPLES: u32 = 256;

fn skip_reason(kind: wgpu::DeviceType, queries: bool) -> Option<&'static str> {
    if kind == wgpu::DeviceType::Cpu {
        Some("software adapter")
    } else if !queries {
        Some("no hardware ray queries exposed")
    } else {
        None
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--original") {
        println!("Original mode: skipped before graphics setup.");
        return ExitCode::SUCCESS;
    }
    if let Err(e) = run(&args) {
        eprintln!("PT lab: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(args: &[String]) -> Result<()> {
    let mut selected = Backends::VULKAN | Backends::DX12;
    for arg in args {
        match arg.as_str() {
            "--vulkan" => selected &= Backends::VULKAN,
            "--dx12" => selected &= Backends::DX12,
            _ => return Err("usage: kq8-pt-lab [--vulkan | --dx12]".into()),
        }
    }
    if selected.is_empty() {
        return Err("select one API or omit both flags to test both".into());
    }

    let logs = Path::new(ROOT).join("logs");
    fs::create_dir_all(&logs)?;
    let mut file = fs::File::create(logs.join("pt-lab.log"))?;
    let mut log = |line: String| -> Result<()> {
        println!("{line}");
        writeln!(file, "{line}")?;
        Ok(())
    };

    log(format!("{}x{} fixed camera, 28 triangles (26 without wall), {SAMPLES} samples for reference images", gpu::WIDTH, gpu::HEIGHT))?;
    let mut passed = 0;
    let mut failed = 0;
    for api in [Backends::VULKAN, Backends::DX12] {
        if !selected.contains(api) {
            continue;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: api,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapters = block_on(instance.enumerate_adapters(api));
        if adapters.is_empty() {
            log(format!("{api:?} SKIP no adapter"))?;
        }
        for (id, adapter) in adapters.iter().enumerate() {
            let info = adapter.get_info();
            let label = format!("{:?}-{id}", info.backend);
            let limits = adapter.limits();
            let queries = adapter.features().contains(RAYS);
            log(format!("{label} {} {:?} driver={} {} ray_query={queries} triangles/BLAS={} instances/TLAS={} storage_binding_bytes={}",
                info.name, info.device_type, info.driver, info.driver_info,
                limits.max_blas_primitive_count, limits.max_tlas_instance_count,
                limits.max_storage_buffer_binding_size))?;
            if let Some(reason) = skip_reason(info.device_type, queries) {
                log(format!("{label} SKIP {reason}"))?;
                continue;
            }
            match probe(adapter, &label) {
                Ok(summary) => {
                    passed += 1;
                    log(format!("{label} PASS {summary}"))?;
                }
                Err(e) => {
                    failed += 1;
                    log(format!("{label} FAIL {e}"))?;
                }
            }
        }
    }
    log(format!("passed={passed} failed={failed}"))?;
    if failed > 0 || passed == 0 {
        return Err("see kq8-artifacts/logs/pt-lab.log".into());
    }
    Ok(())
}

fn probe(adapter: &wgpu::Adapter, label: &str) -> Result<String> {
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some(label),
        required_features: RAYS | (adapter.features() & Features::TIMESTAMP_QUERY),
        required_limits:
            wgpu::Limits::default().using_minimum_supported_acceleration_structure_values(),
        // SAFETY: acknowledge wgpu's experimental API risks only in this standalone
        // process, for a checked feature and a fixed, locally authored scene.
        experimental_features: unsafe { wgpu::ExperimentalFeatures::enabled() },
        ..Default::default()
    }))?;
    let pipeline = gpu::pipeline(&device)?;
    let scene = scene::Scene::build(&device, &queue, true);
    let renderer = gpu::Renderer::new(&device, &queue, &pipeline, &scene);
    let direct = renderer.render(0)?;
    let one = renderer.render(1)?;
    let four = renderer.render(4)?;
    let bounce = renderer.render(SAMPLES)?;
    let timing = renderer.benchmark()?;
    let control_scene = scene::Scene::build(&device, &queue, false);
    let control = gpu::Renderer::new(&device, &queue, &pipeline, &control_scene).render(SAMPLES)?;
    let summary = check::compare(&direct, &bounce, &control)?;
    let one_error = check::red_error(&one, &bounce)?;
    let four_error = check::red_error(&four, &bounce)?;
    let dir = Path::new(ROOT).join("pt-lab").join(label);
    fs::create_dir_all(&dir)?;
    for (name, image) in [
        ("direct", &direct),
        ("one-sample", &one),
        ("four-samples", &four),
        ("bounce", &bounce),
        ("no-wall", &control),
    ] {
        check::preview(&dir, name, image)?;
    }
    Ok(format!(
        "{summary}\n{label} red RMS error 1 sample={one_error:.5} 4 samples={four_error:.5}\n{label} {timing}\n{label} previews={}",
        dir.display()
    ))
}

#[test]
fn unsupported_or_software_devices_are_skipped() {
    use wgpu::DeviceType::*;
    assert!(skip_reason(Cpu, true).is_some());
    assert!(skip_reason(DiscreteGpu, false).is_some());
    assert!(skip_reason(IntegratedGpu, true).is_none());
}
