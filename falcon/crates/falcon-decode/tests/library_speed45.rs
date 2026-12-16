//! Decode-only measurements of explicitly configured, locally available approved fixtures.
//! Never creates a Library/photo session, writes an input, or reports private identities/metadata.
use falcon_decode::{head::{self, FileRole}, roll_thumb, Shot, SrcKind};
use std::{path::PathBuf, time::Instant};

fn fixtures() -> Vec<Shot> {
    let mut paths = std::collections::BTreeSet::new();
    for var in ["FALCON_PHOTO_TEST_DIR", "FALCON_STANDARD_TESTKIT", "FALCON_HEIC_TESTKIT", "FALCON_OTHER_RAW_TEST_DIR", "FALCON_EDGE_TESTKIT"] {
        let value = std::env::var_os(var).filter(|s| !s.is_empty()).or_else(|| {
            cfg!(windows).then(|| std::env::var_os(format!("{var}_WINDOWS"))).flatten()
        });
        let Some(value) = value else { continue };
        let Ok(entries) = std::fs::read_dir(PathBuf::from(value)) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_file()) && !falcon_decode::file_is_cloud_placeholder(&p) { paths.insert(p); }
        }
    }
    paths.into_iter().filter_map(|p| {
        let ext = p.extension()?.to_str()?.to_ascii_lowercase();
        let (kind, raw) = match ext.as_str() {
            "jpg" | "jpeg" => (SrcKind::Jpeg, false),
            "cr2" | "cr3" | "nef" | "arw" | "raf" | "dng" | "orf" | "rw2" => (SrcKind::Jpeg, true),
            "heic" | "heif" => (SrcKind::Heic, false),
            "png" => (SrcKind::Png, false), "tif" | "tiff" => (SrcKind::Tiff, false),
            "webp" => (SrcKind::Webp, false), "jxl" => (SrcKind::Jxl, false),
            "bmp" => (SrcKind::Bmp, false), "gif" => (SrcKind::Gif, false), _ => return None,
        };
        Some(Shot { id: 0, name: String::new(), has_raw: raw, has_jpg: !raw,
            raw: raw.then(|| p.clone()), jpg: (!raw).then_some(p), kind,
            sniffed: None, cloud_placeholder: false })
    }).collect()
}

#[test]
#[ignore = "approved-set decode timing only; emits aggregate counts and times"]
fn approved_set_decode_costs_only() {
    let shots = fixtures();
    if shots.is_empty() { println!("MEASURE45_APPROVED configured_local_files=0 unavailable=1"); return; }
    let mut facts = Vec::new();
    let start = Instant::now();
    for shot in &shots {
        let p = shot.jpg.as_deref().or(shot.raw.as_deref()).unwrap();
        facts.push(head::read_file_facts(p, if shot.has_jpg { FileRole::Finished } else { FileRole::Raw }));
    }
    println!("MEASURE45_APPROVED configured_local_files={} raw_files={} head_ms={:.3} embedded_files={}",
        shots.len(), shots.iter().filter(|s| s.has_raw).count(), start.elapsed().as_secs_f64()*1000.,
        facts.iter().filter(|f| !f.embedded.is_empty()).count());
    for pixels in [256, 512, 1024] {
        let mut samples = Vec::new(); let mut failed = 0; let mut sharp = 0; let mut soft = 0;
        for (shot, facts) in shots.iter().zip(&facts) {
            let start = Instant::now();
            let result = roll_thumb::decode(shot, facts, pixels, |ready, _| { if ready { sharp += 1; } else { soft += 1; } true });
            samples.push(start.elapsed().as_secs_f64()*1000.);
            if result.is_err() { failed += 1; }
        }
        samples.sort_by(f64::total_cmp);
        println!("MEASURE45_APPROVED pixels={pixels} files={} sharp={sharp} soft={soft} failed={failed} serial_total_ms={:.3} per_file_median_ms={:.3} per_file_min_ms={:.3} per_file_max_ms={:.3}",
            shots.len(), samples.iter().sum::<f64>(), samples[samples.len()/2], samples[0], samples[samples.len()-1]);
    }
}

fn replay<R: std::io::Read + std::io::Seek>(reader: &mut R, len: u64,
    facts: &head::HeadFacts, pixels: u32, measured: bool) -> roll_thumb::EmbeddedTiming {
    let mut timing = roll_thumb::EmbeddedTiming::default();
    let mut soft = false;
    for picture in roll_thumb::candidates(facts) {
        let result = if measured {
            roll_thumb::embedded_measured(reader, len, picture, facts, pixels, !soft, &mut timing)
        } else { roll_thumb::embedded(reader, len, picture, facts, pixels, !soft) };
        if let Ok(frame) = result {
            if soft || frame.w.max(frame.h) >= pixels.min(facts.stored_dims.map_or(pixels, |(w,h)| w.max(h))) { return timing; }
            soft = true;
        }
    }
    panic!("generated embedded replay did not produce a covering picture");
}

struct FileReads {
    file: std::fs::File,
    calls: std::sync::Arc<std::sync::atomic::AtomicU64>,
}
impl std::io::Read for FileReads {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::io::Read::read(&mut self.file, out)
    }
}
impl std::io::Seek for FileReads {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> { std::io::Seek::seek(&mut self.file, pos) }
}

/// Same candidate order, DCT stop and Lanczos finish as the embedded production path.
/// The buffered comparison isolates filesystem read amplification without changing pixels.
#[test]
#[ignore = "generated decode/read/scale split and worker floor; timing is not a pass/fail target"]
fn generated_embedded_decode_stage_floor() {
    let root = PathBuf::from(std::env::var_os("FALCON_MEASURE45_SINGLE").expect("set generated fixture variable"));
    assert!(root.parent().unwrap().join(".falcon-generated-measure45").is_file(), "generated fixture marker");
    let mut paths: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jpg")).collect();
    paths.sort();
    assert_eq!(paths.len(), 78, "generated fixture count");
    let head_start = Instant::now();
    let files: Vec<_> = paths.iter().map(|p| (p.clone(), std::fs::metadata(p).unwrap().len(), head::read_file_facts(p, FileRole::Finished))).collect();
    assert!(files.iter().all(|(_,_,f)| f.embedded.len() >= 2), "generated previews reached the actual parser");
    println!("MEASURE45_FLOOR files={} head_ms={:.3}", files.len(), head_start.elapsed().as_secs_f64()*1000.);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let pixels = std::env::var("FALCON_MEASURE45_PIXELS").ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(256);
    let mut widths = vec![8, cores]; widths.sort(); widths.dedup();
    for buffered in [false, true] {
        for &workers in &widths {
            let mut samples = Vec::new();
            let mut stages = (0., roll_thumb::EmbeddedTiming::default(), 0);
            for trial in 0..4 {
                let measured = trial == 3;
                let next = std::sync::atomic::AtomicUsize::new(0);
                let calls = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
                let wall = Instant::now();
                let rows = std::thread::scope(|scope| {
                    let jobs: Vec<_> = (0..workers).map(|_| scope.spawn(|| {
                        let mut total = roll_thumb::EmbeddedTiming::default();
                        loop {
                            let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some((path,len,facts)) = files.get(at) else { break };
                            let file = std::fs::File::open(path).expect("generated fixture read");
                            let row = if measured {
                                let file = FileReads { file, calls: calls.clone() };
                                if buffered { replay(&mut std::io::BufReader::with_capacity(128*1024,file), *len, facts, pixels, true) }
                                else { replay(&mut {file}, *len, facts, pixels, true) }
                            } else if buffered {
                                replay(&mut std::io::BufReader::with_capacity(128*1024,file), *len, facts, pixels, false)
                            } else { replay(&mut {file}, *len, facts, pixels, false) };
                            total.read_ns += row.read_ns; total.decode_ns += row.decode_ns;
                            total.scale_ns += row.scale_ns; total.read_calls += row.read_calls; total.read_bytes += row.read_bytes;
                        }
                        total
                    })).collect();
                    jobs.into_iter().map(|j| j.join().expect("decode measurement worker")).collect::<Vec<_>>()
                });
                let elapsed = wall.elapsed().as_secs_f64()*1000.;
                let system_calls = calls.load(std::sync::atomic::Ordering::Relaxed);
                let mut totals = roll_thumb::EmbeddedTiming::default();
                for row in rows {
                    totals.read_ns += row.read_ns; totals.decode_ns += row.decode_ns; totals.scale_ns += row.scale_ns;
                    totals.read_calls += row.read_calls; totals.read_bytes += row.read_bytes;
                }
                if measured { stages = (elapsed, totals, system_calls); } else { samples.push(elapsed); }
            }
            samples.sort_by(f64::total_cmp);
            let (instrumented_wall, totals, system_calls) = stages;
            println!("MEASURE45_FLOOR pixels={pixels} files={} workers={workers} buffered={buffered} wall_median_ms={:.3} wall_min_ms={:.3} wall_max_ms={:.3} instrumented_wall_ms={instrumented_wall:.3} worker_read_ms={:.3} worker_decode_ms={:.3} worker_scale_ms={:.3} consumer_read_calls={} consumer_read_bytes={} system_read_calls={system_calls}",
                files.len(), samples[1], samples[0], samples[2], totals.read_ns as f64/1e6, totals.decode_ns as f64/1e6,
                totals.scale_ns as f64/1e6, totals.read_calls, totals.read_bytes);
        }
    }
}

#[test]
#[ignore = "generated retained-thumbnail byte cost by resolution class; run after speed changes"]
fn generated_session_store_cost_by_class() {
    let root = PathBuf::from(std::env::var_os("FALCON_MEASURE45_SINGLE").expect("set generated fixture variable"));
    assert!(root.parent().unwrap().join(".falcon-generated-measure45").is_file(), "generated fixture marker");
    let mut paths: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jpg")).collect();
    paths.sort();
    assert_eq!(paths.len(), 78, "generated fixture count");
    let files: Vec<_> = paths.into_iter().map(|p| {
        let facts = head::read_file_facts(&p, FileRole::Finished);
        (Shot { id: 0, name: String::new(), has_raw: false, has_jpg: true,
            raw: None, jpg: Some(p), kind: SrcKind::Jpeg, sniffed: None, cloud_placeholder: false }, facts)
    }).collect();
    for class in [128, 256, 512, 1024, 2048] {
        let mut costs = Vec::new(); let mut raw = 0usize;
        for (shot, facts) in &files {
            let mut packed = None;
            roll_thumb::decode(shot, facts, class, |sharp, frame| {
                if sharp { raw += frame.rgba.len(); packed = Some(roll_thumb::packed::Packed::new(&frame)); }
                true
            }).expect("generated thumbnail decode");
            costs.push(packed.expect("generated sharp frame").bytes() + 768);
        }
        let sum: usize = costs.iter().sum();
        let average = sum as f64 / costs.len() as f64;
        println!("MEASURE45_STORE class={class} files={} overhead_per_photo=768 average_total_bytes={average:.3} min_total_bytes={} max_total_bytes={} average_rgba_bytes={:.3} year_photos=45204 year_total_bytes={:.0} year_mib={:.3}",
            costs.len(), costs.iter().min().unwrap(), costs.iter().max().unwrap(), raw as f64 / costs.len() as f64,
            average * 45204., average * 45204. / 1048576.);
    }
}

/// Compare the main-image fallback and the camera-preview source over the same generated shots.
/// The count describes these separately encoded pictures; matching or differing bytes are valid.
#[test]
#[ignore = "generated camera sources, numeric stage timings and exact byte comparison"]
fn generated_photo_and_embedded_sources() {
    use std::time::Duration;
    let root = PathBuf::from(std::env::var_os("FALCON_MEASURE45_SINGLE").expect("generated fixture"));
    assert!(root.parent().unwrap().join(".falcon-generated-measure45").is_file());
    let shots = falcon_decode::scan_folder(&root).unwrap();
    assert_eq!(shots.len(), 78);
    let mut read = Duration::ZERO;
    let mut decode = Duration::ZERO;
    let mut finish = Duration::ZERO;
    let mut embedded = Duration::ZERO;
    let mut bytes = 0;
    let mut differences = 0;
    let mut output = (0, 0);
    for shot in &shots {
        let start = Instant::now();
        let source = falcon_decode::jpeg_bytes(shot).unwrap();
        read += start.elapsed();
        bytes += source.len();
        drop(source);
        let start = Instant::now();
        let (rgb, w, h) = falcon_decode::decode_source_scaled(shot, falcon_decode::fast_decode_target(256, true)).unwrap();
        decode += start.elapsed();
        output = (w, h);
        let start = Instant::now();
        let (rgba, w, h) = falcon_decode::finish_fast_rgba(rgb, w, h, 256).unwrap();
        finish += start.elapsed();
        let start = Instant::now();
        let mut file = std::fs::File::open(shot.jpg.as_ref().unwrap()).unwrap();
        let facts = head::finished_preview_facts(shot, &mut file).unwrap();
        let frame = roll_thumb::shared_preview(&mut file, &facts, 256, None)
            .expect("generated camera picture supplies a covering preview");
        if (frame.w, frame.h) != (w, h) || frame.rgba != rgba {
            differences += 1;
        }
        embedded += start.elapsed();
    }
    println!("SOURCE45 photos={} byte_differences={} bytes={} dct_w={} dct_h={} warm_read_ms={:.3} master_read_and_decode_ms={:.3} finish_ms={:.3} embedded_head_and_decode_ms={:.3}",
        shots.len(), differences, bytes, output.0, output.1, read.as_secs_f64()*1000., decode.as_secs_f64()*1000.,
        finish.as_secs_f64()*1000., embedded.as_secs_f64()*1000.);
}
