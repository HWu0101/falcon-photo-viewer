//! The Library's rough first date placement. Port of date_shortcut S3rM/S3rG/S3rN k=5.
//! Pure listing facts and dependent read batches; no file, scheduler, clock or window access.
//! The reference's process-global SPLIT_GAPS switch is fixed on here, so concurrent trees are independent.
//! Reference: date_shortcut/src/methods.rs, S3rM(5); the generated-study goldens are in tests.rs.

pub struct ListFolder {
    pub names: Vec<String>,
    /// File times in local wall-clock seconds (the same naive base as capture dates).
    pub m: Vec<i64>,
    /// Exact remembered/read dates. Outer None is unread; inner None is read without a date.
    pub known: Vec<Option<Option<i64>>>,
    pub month: Option<(i64, i64)>, // [start, end) of the year and month the folder's name carries
}

pub trait Oracle {
    /// Real reads of (folder, index), one answer per request in the same order.
    /// None means read without a capture date; Err cancels without publishing a partial outcome.
    /// The caller supplies only eligible local photos and owns scheduling/cloud-access policy.
    fn read(&mut self, reqs: &[(u32, u32)]) -> Result<Vec<Option<i64>>, Cancelled>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;
impl<F> Oracle for F
where
    F: FnMut(&[(u32, u32)]) -> Result<Vec<Option<i64>>, Cancelled>,
{
    fn read(&mut self, reqs: &[(u32, u32)]) -> Result<Vec<Option<i64>>, Cancelled> {
        self(reqs)
    }
}
/// Why a real read was made (for the read breakdown).
pub const R_ALL: u8 = 0;
pub const R_SAMPLE: u8 = 1;
pub const R_SPLIT: u8 = 2;
pub const R_DATELESS_FULL: u8 = 3;
pub const R_FALLBACK: u8 = 4;
pub const R_VERIFY: u8 = 5;
pub const R_BISECT: u8 = 6;
pub const R_DATELESS_CHECK: u8 = 7;

#[derive(Clone, Copy, Debug)]
struct Tol {
    pub agree: i64,   // S2: samples' (e - m) must agree within this
    pub between: i64, // S2: a prediction may lie this far outside its two samples' dates
    pub mono: i64,    // S2: m may step back this much between name neighbours (2 s stamps)
    pub max_depth: u32,
}

const TOL: Tol = Tol {
    agree: 10,
    between: 10,
    mono: 2,
    max_depth: 2,
};

pub struct Outcome {
    /// Initial exact dates plus completed samples; the same nested-option meaning as ListFolder.
    pub known: Vec<Vec<Option<Option<i64>>>>,
    /// Photos whose estimate was bounded by the named month (also applies to read-no-date).
    pub month_bounded: Vec<(u32, u32)>,
    /// Placement key per photo: capture date, estimate, or file time (possibly month bounded).
    pub est: Vec<Vec<i64>>,
    pub read: Vec<Vec<bool>>,
    pub reads: usize,
    pub rounds: usize,
    pub seg_total: usize,          // S2/S3: segments tried
    pub seg_fallback: usize,       // S2/S3: segments that could not be calibrated and were read
    pub units_total: usize,        // S2/S3: folders (S2) or name series (S3)
    pub units_fallback: usize,     // ... that had any part fall back
    pub log: Vec<(u32, u32, u8)>,  // every real read with its reason
    pub dateless: Vec<(u32, u32)>, // S3n: unread photos given their file time by the dateless rule
    pub unsure: Vec<(u32, u32)>,   // S3r: photos placed without a check passing (marked unsure)
    pub dated: Vec<Vec<bool>>,     // read and carrying a date
}

struct St<'a> {
    lf: &'a [ListFolder],
    known: Vec<Vec<Option<Option<i64>>>>,
    reads: usize,
    rounds: usize,
    log: Vec<(u32, u32, u8)>,
    dateless: Vec<(u32, u32)>,
    unsure: Vec<(u32, u32)>,
}

impl<'a> St<'a> {
    fn new(lf: &'a [ListFolder]) -> Self {
        St {
            lf,
            known: lf.iter().map(|f| f.known.clone()).collect(),
            reads: 0,
            rounds: 0,
            log: Vec::new(),
            dateless: Vec::new(),
            unsure: Vec::new(),
        }
    }
    fn batch(
        &mut self,
        o: &mut dyn Oracle,
        mut reqs: Vec<(u32, u32)>,
        why: u8,
    ) -> Result<(), Cancelled> {
        reqs.retain(|&(f, i)| self.known[f as usize][i as usize].is_none());
        reqs.sort_unstable();
        reqs.dedup();
        if reqs.is_empty() {
            return Ok(());
        }
        let got = o.read(&reqs)?;
        assert_eq!(got.len(), reqs.len(), "one answer per requested sample");
        for (&(f, i), g) in reqs.iter().zip(got) {
            self.known[f as usize][i as usize] = Some(g);
        }
        self.reads += reqs.len();
        self.rounds += 1;
        self.log.extend(reqs.iter().map(|&(f, i)| (f, i, why)));
        Ok(())
    }
    fn date(&self, f: usize, i: usize) -> Option<i64> {
        self.known[f][i].flatten()
    }
    fn finish(self, est: Vec<Vec<i64>>, extra: (usize, usize, usize, usize)) -> Outcome {
        let read = self
            .known
            .iter()
            .map(|v| v.iter().map(|k| k.is_some()).collect())
            .collect();
        let dated = self
            .known
            .iter()
            .map(|v| v.iter().map(|k| matches!(k, Some(Some(_)))).collect())
            .collect();
        Outcome {
            known: self.known,
            month_bounded: Vec::new(),
            dated,
            est,
            read,
            reads: self.reads,
            rounds: self.rounds,
            seg_total: extra.0,
            seg_fallback: extra.1,
            units_total: extra.2,
            units_fallback: extra.3,
            log: self.log,
            dateless: self.dateless,
            unsure: self.unsure,
        }
    }
}

fn spread(lo: usize, hi: usize, k: usize) -> Vec<usize> {
    let n = hi - lo + 1;
    if n <= k {
        return (lo..=hi).collect();
    }
    let mut v: Vec<usize> = (0..k)
        .map(|j| lo + ((j as f64) * (n - 1) as f64 / (k - 1) as f64).round() as usize)
        .collect();
    v.dedup();
    v
}

/// Interpolate along the name order between dated anchors (S1 / S1b estimate).
fn interp_est(st: &St, f: usize, order: &[usize]) -> Vec<(usize, i64)> {
    let anchors: Vec<(usize, i64)> = order
        .iter()
        .enumerate()
        .filter_map(|(pos, &i)| st.date(f, i).map(|d| (pos, d)))
        .collect();
    let mut out = Vec::new();
    let mut a = 0usize; // index into anchors of the last anchor at or before pos
    for (pos, &i) in order.iter().enumerate() {
        if let Some(k) = st.known[f][i] {
            out.push((i, k.unwrap_or(st.lf[f].m[i])));
            continue;
        }
        while a + 1 < anchors.len() && anchors[a + 1].0 <= pos {
            a += 1;
        }
        let v = if anchors.is_empty() {
            st.lf[f].m[i]
        } else if anchors[a].0 > pos {
            anchors[0].1
        } else if a + 1 < anchors.len() {
            let (pa, ea) = anchors[a];
            let (pb, eb) = anchors[a + 1];
            ea + ((eb - ea) as f64 * (pos - pa) as f64 / (pb - pa) as f64).round() as i64
        } else {
            anchors[a].1
        };
        out.push((i, v));
    }
    out
}

fn day(s: i64) -> i64 {
    s.div_euclid(86400)
}

/// Measured S3rM k=5: date names, counter series/gaps, calibrated file times, tolerant month bound.
/// Names must be in natural order and all three per-photo vectors have the same length.
/// No filesystem access: the callback reads one dependent batch and may cancel the calculation.
pub fn place(lf: &[ListFolder], o: &mut dyn Oracle) -> Result<Outcome, Cancelled> {
    for f in lf {
        assert_eq!(f.names.len(), f.m.len());
        assert_eq!(f.known.len(), f.m.len());
    }
    let (k, tol, nf) = (5, TOL, lf.len());
    let mut st = St::new(lf);
    let mut est: Vec<Vec<i64>> = lf.iter().map(|f| f.m.clone()).collect();
    let mut units: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut name_units: Vec<(usize, Vec<usize>, Vec<i64>)> = Vec::new();
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for f in 0..nf {
        let dn: Vec<(usize, i64)> = (0..lf[f].m.len())
            .filter_map(|i| name_date(&lf[f].names[i]).map(|d| (i, d)))
            .collect();
        let is_dn: std::collections::HashSet<usize> = dn.iter().map(|x| x.0).collect();
        if dn.len() >= 2 {
            name_units.push((
                f,
                dn.iter().map(|x| x.0).collect(),
                dn.iter().map(|x| x.1).collect(),
            ));
        }
        for u in series(&lf[f].names) {
            let u: Vec<usize> = u
                .into_iter()
                .filter(|i| dn.len() < 2 || !is_dn.contains(i))
                .collect();
            if u.is_empty() {
                continue;
            }
            for part in split_counter_gaps(&lf[f].names, u) {
                units.push((f, part));
            }
        }
    }
    let mut reqs = Vec::new();
    for (f, ord, _) in &name_units {
        for p in spread(0, ord.len() - 1, k) {
            reqs.push((*f as u32, ord[p] as u32));
        }
    }
    st.batch(o, reqs, R_SAMPLE)?;
    for (f, ord, dates) in name_units {
        let ok = spread(0, ord.len() - 1, k)
            .into_iter()
            .all(|p| matches!(st.known[f][ord[p]], Some(Some(e)) if (e - dates[p]).abs() <= 2));
        if ok {
            for (p, &i) in ord.iter().enumerate() {
                if st.known[f][i].is_none() {
                    est[f][i] = dates[p];
                }
            }
        } else {
            units.push((f, ord));
        }
    }

    let (segs_total, segs_fb, units_fb) =
        s2(&mut st, o, &units, k, tol, &mut est, true, true, true)?;
    for f in 0..nf {
        #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
        for i in 0..lf[f].m.len() {
            if let Some(kd) = st.known[f][i] {
                est[f][i] = kd.unwrap_or(lf[f].m[i]);
            }
        }
    }
    let mut out = st.finish(est, (segs_total, segs_fb, units.len(), units_fb));
    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
    for f in 0..nf {
        let Some((lo, hi)) = lf[f].month else {
            continue;
        };
        let nd = out.dated[f].iter().filter(|&&d| d).count();
        let no = (0..lf[f].m.len())
            .filter(|&i| out.dated[f][i] && (out.est[f][i] < lo || out.est[f][i] >= hi))
            .count();
        // One received photo cannot discredit a month's name: >=2 and >=20% must disagree.
        if no >= 2 && no * 5 >= nd {
            continue;
        }
        let mut bounded = Vec::new();
        month_bound(
            &lf[f],
            f,
            &mut out.est[f],
            Some((&out.dated[f], &mut bounded)),
        );
        out.unsure.extend(bounded.iter().copied());
        out.month_bounded.extend(bounded);
    }
    Ok(out)
}
/// The year and month a folder's own name (its last path part) carries: `YYYYMM__`, `YYYYMM_a`,
/// `YYYY-MM`, `YYYY-MM (n)`. [first second of the month, first second of the next).
pub fn folder_month(path: &str) -> Option<(i64, i64)> {
    let last = path.rsplit(['/', '\\']).next()?;
    let b = last.as_bytes();
    let (y, m) = if b.len() == 8
        && b[..6].iter().all(|c| c.is_ascii_digit())
        && b[6] == b'_'
        && (b[7] == b'_' || b[7].is_ascii_lowercase())
    {
        (&last[0..4], &last[4..6])
    } else if b.len() >= 7
        && b[..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b'-'
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && (b.len() == 7 || (last[7..].starts_with(" (") && last.ends_with(')')))
    {
        (&last[0..4], &last[5..7])
    } else {
        return None;
    };
    let (y, m): (i64, i64) = (y.parse().ok()?, m.parse().ok()?);
    if !(1..=12).contains(&m) {
        return None;
    }
    let lo = exif_datetime_epoch(&format!("{y:04}:{m:02}:01 00:00:00"))?;
    let (y2, m2) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let hi = exif_datetime_epoch(&format!("{y2:04}:{m2:02}:01 00:00:00"))?;
    Some((lo, hi))
}

/// The month bound: an estimate outside the folder's month is replaced by name position inside the
/// month (the file time is kept where it lies inside). The supplied mask protects capture dates;
/// photos read without a date may still be bounded. Replaced entries are reported as unsure.
#[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
fn month_bound(
    lf: &ListFolder,
    f: usize,
    est: &mut [i64],
    mut read: Option<(&Vec<bool>, &mut Vec<(u32, u32)>)>,
) {
    let Some((lo, hi)) = lf.month else { return };
    let n = lf.m.len();
    for i in 0..n {
        if let Some((r, _)) = &read {
            if r[i] {
                continue;
            }
        }
        if est[i] < lo || est[i] >= hi {
            est[i] = lo + (((i as f64 + 0.5) / n as f64) * (hi - lo) as f64) as i64;
            if let Some((_, u)) = &mut read {
                u.push((f as u32, i as u32));
            }
        }
    }
}

/// Split a series (in its counter order) where the counter jumps by more than 200 (several phones'
/// counters in one month folder are separate blocks of numbers); the 9999 -> 0001 wrap is no jump.
fn split_counter_gaps(names: &[String], u: Vec<usize>) -> Vec<Vec<usize>> {
    let ctr = |nm: &str| -> i64 {
        let stem = nm.rsplit_once('.').map(|x| x.0).unwrap_or(nm);
        let b = stem.as_bytes();
        let mut best = None;
        let mut q = 0;
        while q < b.len() {
            if b[q].is_ascii_digit() {
                let s = q;
                while q < b.len() && b[q].is_ascii_digit() {
                    q += 1;
                }
                if q - s >= 3 {
                    best = Some((s, q));
                }
            } else {
                q += 1;
            }
        }
        best.and_then(|(s, e)| stem[s..e].parse().ok()).unwrap_or(0)
    };
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut prev: Option<i64> = None;
    for i in u {
        let c = ctr(&names[i]);
        let wrap = matches!(prev, Some(p) if p > 9000 && c < 1000);
        if prev.is_none() || (!wrap && (c - prev.unwrap()).abs() > 200) {
            out.push(Vec::new());
        }
        out.last_mut().unwrap().push(i);
        prev = Some(c);
    }
    out
}

/// A name that carries the date and time: `YYYYMMDD_HHMMSS` at the start of the stem (a suffix such as
/// `_1` or `(1)` may follow). Naive seconds.
pub fn name_date(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    if b.len() < 15
        || b[8] != b'_'
        || !b[..8].iter().all(|c| c.is_ascii_digit())
        || !b[9..15].iter().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    if b.len() > 15 && b[15].is_ascii_digit() {
        return None;
    }
    exif_datetime_epoch(&format!(
        "{}:{}:{} {}:{}:{}",
        &name[0..4],
        &name[4..6],
        &name[6..8],
        &name[9..11],
        &name[11..13],
        &name[13..15]
    ))
}

/// Split a folder's names into series: same text before the last digit run, same text after it
/// (lower case, extension included). Within a series the order is the counter's; a counter that
/// wraps (both < 1000 and > 9000 present with a jump of more than 5000) is rotated.
pub fn series(names: &[String]) -> Vec<Vec<usize>> {
    use std::collections::BTreeMap;
    let mut g: BTreeMap<String, Vec<(u64, usize)>> = BTreeMap::new();
    for (i, nm) in names.iter().enumerate() {
        let b = nm.as_bytes();
        let mut end = b.len();
        // the extension dot stays in the suffix
        let stem_end = nm.rfind('.').unwrap_or(b.len());
        end = end.min(stem_end);
        // the counter: the rightmost digit run of 3 or more digits, else the rightmost run
        // ("IMG_0001 (2)" counts by 0001; its "(2)" stays in the series key)
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut q = 0;
        while q < end {
            if b[q].is_ascii_digit() {
                let s = q;
                while q < end && b[q].is_ascii_digit() {
                    q += 1;
                }
                runs.push((s, q));
            } else {
                q += 1;
            }
        }
        let (s2, e2) = runs
            .iter()
            .rev()
            .find(|r| r.1 - r.0 >= 3)
            .or(runs.last())
            .copied()
            .unwrap_or((end, end));
        let (key, c) = if s2 == e2 {
            (nm.to_ascii_lowercase(), 0)
        } else {
            (
                format!(
                    "{}#{}",
                    nm[..s2].to_ascii_lowercase(),
                    nm[e2..].to_ascii_lowercase()
                ),
                nm[s2..e2].parse().unwrap_or(0),
            )
        };
        g.entry(key).or_default().push((c, i));
    }
    let mut out = Vec::new();
    for (_, mut v) in g {
        v.sort();
        // rotate a wrap
        if v.len() > 1 && v[0].0 < 1000 && v[v.len() - 1].0 > 9000 {
            if let Some(p) = (1..v.len()).find(|&p| v[p].0 - v[p - 1].0 > 5000) {
                v.rotate_left(p);
            }
        }
        out.push(v.into_iter().map(|(_, i)| i).collect());
    }
    out
}

/// S2 over units (each a list of a folder's photo indices in the order to check).
fn s2(
    st: &mut St,
    o: &mut dyn Oracle,
    units: &[(usize, Vec<usize>)],
    k: usize,
    tol: Tol,
    est: &mut [Vec<i64>],
    mine: bool,
    dateless_rule: bool,
    rough: bool,
) -> Result<(usize, usize, usize), Cancelled> {
    #[derive(Clone)]
    struct Seg {
        u: usize,
        lo: usize,
        hi: usize,
        depth: u32,
    }
    let mut segs: Vec<Seg> = units
        .iter()
        .enumerate()
        .map(|(u, (_, ord))| Seg {
            u,
            lo: 0,
            hi: ord.len() - 1,
            depth: 0,
        })
        .collect();
    let mut first = true;
    if dateless_rule {
        // S3n: k samples per series; a series whose samples all lack a date gets up to k more, spread
        // between them; if those lack a date too, the whole series is taken as dateless and keeps
        // its file times without further reads
        let mut reqs = Vec::new();
        for (f, ord) in units {
            for p in spread(0, ord.len() - 1, k) {
                reqs.push((*f as u32, ord[p] as u32));
            }
        }
        st.batch(o, reqs, R_SAMPLE)?;
        first = false;
        let all_undated = |st: &St, f: usize, ord: &[usize]| {
            let mut any = false;
            for &i in ord {
                match st.known[f][i] {
                    Some(Some(_)) => return false,
                    Some(None) => any = true,
                    None => {}
                }
            }
            any
        };
        let mut reqs = Vec::new();
        for (f, ord) in units {
            if !all_undated(st, *f, ord) {
                continue;
            }
            let extra: Vec<usize> = spread(0, ord.len() - 1, 2 * k + 1)
                .into_iter()
                .filter(|&p| st.known[*f][ord[p]].is_none())
                .take(k)
                .collect();
            for p in extra {
                reqs.push((*f as u32, ord[p] as u32));
            }
        }
        st.batch(o, reqs, R_DATELESS_CHECK)?;
        let mut keep = Vec::new();
        for sg in segs.drain(..) {
            let (f, ord) = (units[sg.u].0, &units[sg.u].1);
            if all_undated(st, f, ord) {
                for &i in ord {
                    if st.known[f][i].is_none() {
                        st.dateless.push((f as u32, i as u32));
                    }
                }
            } else {
                keep.push(sg);
            }
        }
        segs = keep;
    }
    let mut calibrated: Vec<(Seg, i64)> = Vec::new();
    let mut fallback_reads: Vec<(u32, u32)> = Vec::new();
    let mut dateless_reads: Vec<(u32, u32)> = Vec::new();
    let mut seg_total = 0;
    let mut seg_fb = 0;
    let mut unit_fb = vec![false; units.len()];
    let mut bisect_segs: Vec<(usize, usize, usize)> = Vec::new();
    while !segs.is_empty() {
        // sample every pending segment
        let mut reqs = Vec::new();
        for s in &segs {
            let (f, ord) = (&units[s.u].0, &units[s.u].1);
            for p in spread(s.lo, s.hi, k) {
                reqs.push((*f as u32, ord[p] as u32));
            }
        }
        st.batch(o, reqs, if first { R_SAMPLE } else { R_SPLIT })?;
        first = false;
        let mut next = Vec::new();
        for s in segs.drain(..) {
            seg_total += 1;
            let (f, ord) = (units[s.u].0, &units[s.u].1);
            let n = s.hi - s.lo + 1;
            let mut d: Vec<i64> = (s.lo..=s.hi)
                .filter_map(|p| st.date(f, ord[p]).map(|e| e - st.lf[f].m[ord[p]]))
                .collect();
            let unread = (s.lo..=s.hi)
                .filter(|&p| st.known[f][ord[p]].is_none())
                .count();
            if unread == 0 {
                continue;
            }
            // S2: every sample agrees. S3 (mine): a majority (>= 60%, at least 2) agrees with the
            // median; the outliers were read anyway.
            let cal = if d.len() < 2 {
                None
            } else if !mine {
                let mx = *d.iter().max().unwrap();
                let mn = *d.iter().min().unwrap();
                if mx - mn <= tol.agree {
                    Some(median(&mut d))
                } else {
                    None
                }
            } else {
                let md = median(&mut d);
                let mut close: Vec<i64> = d
                    .iter()
                    .copied()
                    .filter(|x| (x - md).abs() <= tol.agree)
                    .collect();
                if close.len() >= 2 && close.len() * 5 >= d.len() * 3 {
                    Some(median(&mut close))
                } else {
                    None
                }
            };
            if let Some(dd) = cal {
                calibrated.push((s, dd));
            } else if s.depth < tol.max_depth && n > 2 * k {
                let mid = (s.lo + s.hi) / 2;
                next.push(Seg {
                    u: s.u,
                    lo: s.lo,
                    hi: mid,
                    depth: s.depth + 1,
                });
                next.push(Seg {
                    u: s.u,
                    lo: mid,
                    hi: s.hi,
                    depth: s.depth + 1,
                });
            } else {
                seg_fb += 1;
                unit_fb[s.u] = true;
                // bisect only where every sample read has a date: a series that mixes dated and
                // undated files (exports, screenshots) is read in full
                let undated = (s.lo..=s.hi).any(|p| matches!(st.known[f][ord[p]], Some(None)));
                if mine && !undated {
                    bisect_segs.push((s.u, s.lo, s.hi));
                } else if d.is_empty() {
                    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
                    for p in s.lo..=s.hi {
                        dateless_reads.push((f as u32, ord[p] as u32));
                    }
                } else {
                    #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
                    for p in s.lo..=s.hi {
                        fallback_reads.push((f as u32, ord[p] as u32));
                    }
                }
            }
        }
        segs = next;
    }
    if rough {
        // S3r: nothing beyond samples and bisection is read; these keep their file times, unsure
        for (f, i) in dateless_reads.into_iter().chain(fallback_reads) {
            if st.known[f as usize][i as usize].is_none() {
                st.unsure.push((f, i));
            }
        }
    } else {
        st.batch(o, dateless_reads, R_DATELESS_FULL)?;
        st.batch(o, fallback_reads, R_FALLBACK)?;
    }
    // S3 (mine): where file times are useless, the owner's day bisection along the series order
    if mine && !bisect_segs.is_empty() {
        loop {
            let mut reqs = Vec::new();
            for &(u, lo, hi) in &bisect_segs {
                let (f, ord) = (units[u].0, &units[u].1);
                let mut prev: Option<i64> = None;
                let mut p = lo;
                while p <= hi {
                    if st.known[f][ord[p]].is_some() {
                        if let Some(e) = st.date(f, ord[p]) {
                            prev = Some(e);
                        }
                        p += 1;
                        continue;
                    }
                    let mut j = p;
                    while j <= hi && st.known[f][ord[j]].is_none() {
                        j += 1;
                    }
                    let mut nx = None;
                    let mut q = j;
                    while q <= hi {
                        if let Some(e) = st.date(f, ord[q]) {
                            nx = Some(e);
                            break;
                        }
                        q += 1;
                    }
                    let resolved =
                        matches!((prev, nx), (Some(a), Some(b)) if day(a) == day(b) && a <= b);
                    if !resolved {
                        reqs.push((f as u32, ord[(p + j - 1) / 2] as u32));
                    }
                    p = j;
                }
            }
            if reqs.is_empty() {
                break;
            }
            st.batch(o, reqs, R_BISECT)?;
        }
        for &(u, lo, hi) in &bisect_segs {
            let (f, ord) = (units[u].0, &units[u].1);
            for (i, v) in interp_est(st, f, &ord[lo..=hi]) {
                if st.known[f][i].is_none() {
                    est[f][i] = v;
                }
            }
        }
    }
    // predictions with checks
    let mut verify = Vec::new();
    let mut rough_rej: Vec<(usize, usize)> = Vec::new();
    let mut rough_pred: std::collections::HashMap<(usize, usize), i64> =
        std::collections::HashMap::new();
    let mut accepted: Vec<(usize, usize, i64)> = Vec::new();
    for (s, dd) in &calibrated {
        let (f, ord) = (units[s.u].0, &units[s.u].1);
        let m = &st.lf[f].m;
        // anchors over the whole unit (dated, read), by position
        let mut prev_anchor: Option<i64> = None;
        let mut p = s.lo;
        // find the anchor at or before lo
        for q in (0..=s.lo).rev() {
            if let Some(e) = st.date(f, ord[q]) {
                prev_anchor = Some(e);
                break;
            }
        }
        // next dated anchor strictly after each position, computed backwards once
        let mut after: Option<i64> = None;
        #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
        for q in s.hi + 1..ord.len() {
            if let Some(e) = st.date(f, ord[q]) {
                after = Some(e);
                break;
            }
        }
        let mut nxt = vec![None; s.hi - s.lo + 1];
        for q in (s.lo..=s.hi).rev() {
            nxt[q - s.lo] = after;
            if let Some(e) = st.date(f, ord[q]) {
                after = Some(e);
            }
        }
        while p <= s.hi {
            let i = ord[p];
            if let Some(Some(e)) = st.known[f][i] {
                prev_anchor = Some(e);
                p += 1;
                continue;
            }
            if st.known[f][i].is_some() {
                p += 1;
                continue;
            }
            let next_anchor = nxt[p - s.lo];
            let pred = m[i] + dd;
            let mut good = prev_anchor.is_some_and(|a| pred >= a - tol.between)
                && next_anchor.is_some_and(|b| pred <= b + tol.between);
            if p > 0 && m[i] < m[ord[p - 1]] - tol.mono {
                good = false;
            }
            if p + 1 < ord.len() && m[i] > m[ord[p + 1]] + tol.mono {
                good = false;
            }
            if good {
                accepted.push((f, i, pred));
            } else {
                verify.push((f as u32, i as u32));
                rough_rej.push((s.u, p));
                rough_pred.insert((f, i), pred);
            }
            p += 1;
        }
    }
    if !rough {
        st.batch(o, verify, R_VERIFY)?;
    }
    for &(f, i, pred) in &accepted {
        if st.known[f][i].is_none() {
            est[f][i] = pred;
        }
    }
    if rough && !rough_rej.is_empty() {
        // S3r: a rejected photo takes a date interpolated by name position between the nearest
        // accepted or read-with-a-date photos of its series, and is marked unsure
        let acc: std::collections::HashMap<(usize, usize), i64> =
            accepted.iter().map(|&(f, i, v)| ((f, i), v)).collect();
        let mut by_unit: std::collections::BTreeMap<usize, Vec<usize>> =
            std::collections::BTreeMap::new();
        for (u, p) in rough_rej {
            by_unit.entry(u).or_default().push(p);
        }
        for (u, ps) in by_unit {
            let (f, ord) = (units[u].0, &units[u].1);
            let val: Vec<Option<i64>> = ord
                .iter()
                .map(|&i| st.date(f, i).or_else(|| acc.get(&(f, i)).copied()))
                .collect();
            let n = ord.len();
            let mut left = vec![None; n];
            let mut last = None;
            for q in 0..n {
                left[q] = last;
                if let Some(v) = val[q] {
                    last = Some((q, v));
                }
            }
            let mut right = vec![None; n];
            last = None;
            for q in (0..n).rev() {
                right[q] = last;
                if let Some(v) = val[q] {
                    last = Some((q, v));
                }
            }
            for p in ps {
                let i = ord[p];
                let v = match (left[p], right[p]) {
                    (Some((pa, a)), Some((pb, b))) => {
                        a + ((b - a) as f64 * (p - pa) as f64 / (pb - pa) as f64).round() as i64
                    }
                    (Some((_, a)), None) => a,
                    (None, Some((_, b))) => b,
                    (None, None) => st.lf[f].m[i],
                };
                // S3rG / S3rM: a rejected photo keeps its calibrated file time when that lies inside the
                // series' span of read dates (phones whose counters interleave), else name position
                let span = val
                    .iter()
                    .flatten()
                    .fold((i64::MAX, i64::MIN), |a, &x| (a.0.min(x), a.1.max(x)));
                let v = match rough_pred.get(&(f, i)) {
                    Some(&pr) if pr >= span.0 && pr <= span.1 => pr,
                    _ => v,
                };
                est[f][i] = v;
                st.unsure.push((f as u32, i as u32));
            }
        }
    }
    Ok((seg_total, seg_fb, unit_fb.iter().filter(|&&b| b).count()))
}

fn exif_datetime_epoch(s: &str) -> Option<i64> {
    let mut v = [0i64; 6];
    let mut n = 0usize;
    for tok in s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|t| !t.is_empty())
    {
        if n == 6 {
            break;
        }
        v[n] = tok.parse().ok()?;
        n += 1;
    }
    if n < 3 {
        return None;
    }
    let (y, mo, d, h, mi, se) = (v[0], v[1], v[2], v[3], v[4], v[5]);
    if !(1..=9999).contains(&y)
        || !(1..=12).contains(&mo)
        || !(1..=31).contains(&d)
        || !(0..=23).contains(&h)
        || !(0..=59).contains(&mi)
        || !(0..=60).contains(&se)
    {
        return None;
    }
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days.checked_mul(86400)?
        .checked_add(h * 3600 + mi * 60 + se)
}

fn median(v: &mut [i64]) -> i64 {
    v.sort_unstable();
    v[v.len() / 2]
}

#[cfg(test)]
mod tests;
