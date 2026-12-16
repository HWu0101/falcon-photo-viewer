use super::*;

/// A pair which could not be restored after a write error needs inspection before retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairFailure {
    Unwritten,
    NeedsInspection,
}

struct Side {
    path: PathBuf,
    before: Option<String>,
    after: String,
}

fn previous(path: &Path) -> Result<Option<String>, SidecarErr> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && m.len() <= XMP_READ_CAP => {
            read_bounded_string(path, XMP_READ_CAP).map(Some)
        }
        Ok(m) if m.is_file() => Err(SidecarErr::TooLarge),
        Ok(_) => Err(SidecarErr::Unrecognised),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(SidecarErr::Io(e)),
    }
}

impl Side {
    fn prepare(path: &Path, target: u8) -> Result<(Option<Self>, SideAction), SidecarErr> {
        let before = previous(path)?;
        let (after, action) = match before.as_ref() {
            None => (fresh_xmp(target), SideAction::SidecarCreated),
            Some(old) => match xmp_surgical_set(old, target) {
                Some((_, false)) => return Ok((None, SideAction::AlreadyTarget)),
                Some((changed, true)) => (changed, SideAction::SidecarUpdated),
                None => return Err(SidecarErr::Unrecognised),
            },
        };
        Ok((
            Some(Self {
                path: path.to_owned(),
                before,
                after,
            }),
            action,
        ))
    }

    fn write(&self) -> bool {
        previous(&self.path).is_ok_and(|v| v == self.before)
            && write_atomic(&self.path, self.after.as_bytes()).is_ok()
    }

    fn restore(&self) -> bool {
        if !previous(&self.path).is_ok_and(|s| s.as_ref() == Some(&self.after)) {
            return false;
        }
        match &self.before {
            None => std::fs::remove_file(&self.path).is_ok(),
            Some(old) => write_atomic(&self.path, old.as_bytes()).is_ok(),
        }
    }
}

/// Use the ordinary worker's source orientations, routing and permission checks. For a
/// pair, prepare both small edits before touching either side, then put the JPEG patch last.
/// An I/O error rolls back only output which still exactly matches this operation's write.
pub fn apply_library_rotation(plan: &RotApplyPlan) -> Result<RotApplyReport, PairFailure> {
    if !plan.finished_is_jpeg && (plan.finished.is_none() || plan.raw.is_none()) {
        let report = apply_rotation(plan);
        return report.ok.then_some(report).ok_or(PairFailure::Unwritten);
    }
    let mut sides = Vec::new();
    let mut jpeg = None;
    let mut report = apply_rotation_with(
        plan,
        |path, before, after| {
            jpeg = Some((path.to_owned(), before, after));
            Ok(JpegPatch::Patched)
        },
        |path, target| match Side::prepare(path, target) {
            Ok((side, action)) => {
                sides.extend(side);
                action
            }
            Err(error) => SideAction::Failed(RotationFailure::sidecar(path, error)),
        },
    );
    if !report.ok {
        return Err(PairFailure::Unwritten);
    }
    let mut written = 0;
    let mut restored = true;
    for side in &sides {
        if !side.write() {
            break;
        }
        written += 1;
    }
    if written == sides.len() {
        match jpeg {
            None => return Ok(report),
            Some((path, before, after)) => {
                match patch_jpeg_with_stamp(&path, before, after) {
                    Ok((_, written)) => {
                        report.jpeg_write = written;
                        return Ok(report);
                    }
                    Err(PatchErr::Verify { .. } | PatchErr::Io(_)) => {
                        // A write/flush/verify error can follow the two-byte mutation.
                        restored = patch_jpeg_orientation(&path, after, before).is_ok();
                    }
                    Err(_) => {}
                }
            }
        }
    }
    for side in sides[..written].iter().rev() {
        restored &= side.restore();
    }
    Err(if restored {
        PairFailure::Unwritten
    } else {
        PairFailure::NeedsInspection
    })
}
