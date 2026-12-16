//! Generated inputs copied from date_shortcut/src/{model,tree}.rs; no photos or filesystem reads.
//! S3rM(5) goldens verified against methods.rs SHA256
//! 26629bca287aea7f9afe69e176302043022376103b790a6cf0fada3ac2a0af1c on 17 November 2026.
//! Two runs of the original matched every estimate, read mask, unsure entry and count: tolerance 0.
//! Counts are (reads, right-day photos, unsure entries, dependent rounds, total photos).
//! Historical 15,359 reads belongs to S3r(5); the assigned S3rM(5) reference gives 15,373.
//! The model's Sydney spring-forward arithmetic is pinned for all host time zones; each generated
//! input was checked against the original Local round trip on the study PC before these goldens.
#[path = "tests/common.rs"]
mod common;
#[path = "tests/model.rs"]
mod model;
#[path = "tests/tree.rs"]
mod tree;
use super::*;

fn listings(lib: &[model::MFolder]) -> Vec<ListFolder> {
    lib.iter()
        .map(|f| ListFolder {
            names: f.photos.iter().map(|p| p.name.clone()).collect(),
            m: f.photos.iter().map(|p| p.m).collect(),
            month: folder_month(&f.name),
            known: vec![None; f.photos.len()],
        })
        .collect()
}
fn run_model(
    lib: &[model::MFolder],
    truth: Option<&[Vec<i64>]>,
) -> (usize, usize, usize, usize, usize) {
    let lf = listings(lib);
    let mut read = |reqs: &[(u32, u32)]| {
        Ok(reqs
            .iter()
            .map(|&(f, i)| lib[f as usize].photos[i as usize].e)
            .collect())
    };
    let out = place(&lf, &mut read).unwrap();
    let right = out
        .est
        .iter()
        .enumerate()
        .map(|(f, dates)| {
            dates
                .iter()
                .enumerate()
                .filter(|&(i, &d)| {
                    let t = truth.map_or_else(
                        || lib[f].photos[i].e.unwrap_or(lib[f].photos[i].m),
                        |t| t[f][i],
                    );
                    d.div_euclid(86400) == t.div_euclid(86400)
                })
                .count()
        })
        .sum();
    let counts = (
        out.reads,
        right,
        out.unsure.len(),
        out.rounds,
        lf.iter().map(|f| f.m.len()).sum(),
    );

    counts
}
/// FALSIFIER: change place's k=5 to k=4; model read/day/unsure counts must disagree.
#[test]
fn study_clean_and_typical() {
    for (scen, expected) in [
        (model::Scen::Clean, (10200, 299998, 33, 2, 300000)),
        (model::Scen::Typical, (15373, 302573, 6738, 11, 302915)),
    ] {
        let lib = model::build(
            model::Size::Lib(300_000, 2000),
            scen,
            0x5EED_0000 + 300_000,
            3,
        );
        assert_eq!(run_model(&lib, None), expected, "{scen:?}");
    }
}
/// FALSIFIER: remove the tolerant month_bound call; phone accuracy/unsure counts must disagree.
#[test]
fn study_phone_shapes() {
    let goldens = [
        [
            (3435, 30994, 1088, 5, 31395),
            (6884, 29277, 2293, 9, 31395),
            (4597, 30028, 1927, 8, 31395),
        ],
        [
            (3435, 30994, 1088, 5, 31395),
            (6884, 29277, 2293, 9, 31395),
            (4597, 30028, 1927, 8, 31395),
        ],
        [
            (3163, 31110, 607, 5, 31395),
            (6403, 29410, 2293, 9, 31395),
            (4308, 30270, 1477, 9, 31395),
        ],
        [
            (1059, 31030, 2640, 9, 31395),
            (4660, 28943, 334, 13, 31395),
            (1091, 26880, 3435, 9, 31395),
        ],
    ];
    for (shape, row) in [
        tree::Shape::PhoneMonth,
        tree::Shape::PeopleMonth,
        tree::Shape::DeviceMonth,
        tree::Shape::Flat,
    ]
    .into_iter()
    .zip(goldens)
    {
        for (var, expected) in [tree::Var::Shoot, tree::Var::Batch, tree::Var::Mix]
            .into_iter()
            .zip(row)
        {
            let t = tree::build(var, shape, tree::seed());
            assert_eq!(
                run_model(&t.folders, Some(&t.truth)),
                expected,
                "{shape:?}/{var:?}"
            );
        }
    }
}
/// FALSIFIER: return the input unchanged in split_counter_gaps, or remove series' wrap rotation.
#[test]
fn interleaved_phones_and_wrapped_counter_keep_their_series() {
    let names: Vec<_> = [
        "IMG_0001.HEIC",
        "IMG_0002.HEIC",
        "IMG_0400.HEIC",
        "IMG_0401.HEIC",
        "IMG_9998.HEIC",
        "IMG_9999.HEIC",
        "DSC_0001.JPG",
        "DSC_0002.JPG",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let parts: Vec<_> = series(&names)
        .into_iter()
        .flat_map(|s| split_counter_gaps(&names, s))
        .collect();
    assert_eq!(parts, vec![vec![6, 7], vec![4, 5, 0, 1], vec![2, 3]]);
    // Same-prefix phones have nonmonotonic/interleaved times: a rejected calibrated prediction
    // inside the series' read span keeps its file-time calibration, rather than name interpolation.
    let base = exif_datetime_epoch("2025:11:01 00:00:00").unwrap();
    let dates: Vec<_> = (0..101)
        .map(|i| base + (if i % 2 == 0 { i } else { 100 - i }) * 86400 / 101)
        .collect();
    let lf = ListFolder {
        names: (0..101).map(|i| format!("IMG_{i:04}.HEIC")).collect(),
        m: dates.iter().map(|d| d + 3600).collect(),
        known: vec![None; 101],
        month: None,
    };
    let out = place(&[lf], &mut |r: &[(u32, u32)]| {
        Ok(r.iter().map(|&(_, i)| Some(dates[i as usize])).collect())
    })
    .unwrap();
    assert_eq!(out.est[0], dates);
    assert!(!out.unsure.is_empty());
}
/// FALSIFIER: disable the dateless_rule argument at s2's call; this needs more than ten reads.
#[test]
fn dateless_series_stops_after_ten_reads() {
    let n = 1000;
    let lf = ListFolder {
        names: (0..n).map(|i| format!("Screenshot {i:04}.png")).collect(),
        m: (0..n as i64).collect(),
        month: None,
        known: vec![None; n],
    };
    let mut reads = 0;
    let out = place(&[lf], &mut |r: &[(u32, u32)]| {
        reads += r.len();
        Ok(vec![None; r.len()])
    })
    .unwrap();
    assert_eq!(reads, 10);
    assert_eq!(out.dateless.len(), 990);
    assert_eq!(out.rounds, 2);
    assert_eq!(out.est[0], (0..n as i64).collect::<Vec<_>>());
}
