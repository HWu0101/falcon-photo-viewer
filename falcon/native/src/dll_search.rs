//! Apply before any optional library loads, including those inside graphics drivers.
//! Falcon ships no DLLs beside the executable and registers no extra directories.
pub(crate) fn restrict() -> bool {
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS,
    };
    // SAFETY: valid search flags, no pointers. This intentionally lasts for the process.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::restrict;
    use crate::hw_child;
    use std::{env, fs, path::PathBuf};
    use windows::{core::HSTRING, Win32::System::LibraryLoader::GetModuleHandleW};

    struct Copies {
        original: PathBuf,
        root: PathBuf,
        files: Vec<PathBuf>,
    }

    impl Drop for Copies {
        fn drop(&mut self) {
            let _ = env::set_current_dir(&self.original);
            for path in &self.files {
                let _ = fs::remove_file(path);
            }
            let _ = fs::remove_dir(self.root.join("path"));
            let _ = fs::remove_dir(&self.root);
        }
    }

    #[test]
    fn only_system_libraries_remain_searchable() {
        if !hw_child::run_here(module_path!(), "only_system_libraries_remain_searchable") { return; }
        let id = std::process::id();
        let root = env::temp_dir().join(format!("falcon-dll-{id}"));
        fs::create_dir(&root).unwrap();
        let mut copies = Copies { original: env::current_dir().unwrap(), root, files: Vec::new() };
        let path = copies.root.join("path");
        fs::create_dir(&path).unwrap();
        env::set_current_dir(&copies.root).unwrap();
        let old = env::var_os("PATH").unwrap_or_default();
        let dirs = std::iter::once(path.clone()).chain(env::split_paths(&old));
        env::set_var("PATH", env::join_paths(dirs).unwrap());
        let exe = env::current_exe().unwrap();
        let system = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
        let mut after = Vec::new();
        for (label, dir) in [("cwd", copies.root.as_path()), ("path", &path), ("exe", exe.parent().unwrap())] {
            let before = format!("falcon-{id}-{label}-before.dll");
            let other = format!("falcon-{id}-{label}-after.dll");
            for name in [&before, &other] {
                let file = dir.join(name);
                fs::File::create_new(&file).unwrap();
                copies.files.push(file.clone());
                fs::copy(system.join("version.dll"), file).unwrap();
            }
            // Only our uniquely named system copies are loaded. Drop each handle immediately.
            drop(unsafe { libloading::Library::new(before) }.unwrap());
            after.push(other);
        }
        assert!(restrict());
        for name in after {
            assert!(unsafe { libloading::Library::new(&name) }.is_err(), "{name} still searchable");
        }
        let name = ["version.dll", "winmm.dll", "winhttp.dll", "cabinet.dll", "wevtapi.dll"]
            .into_iter()
            .find(|name| system.join(name).is_file()
                && unsafe { GetModuleHandleW(&HSTRING::from(*name)) }.is_err())
            .expect("a system DLL that is not already mapped");
        drop(unsafe { libloading::Library::new(name) }.unwrap());
    }

    #[test]
    fn nvidia_decoder_after_restriction() {
        if !hw_child::run_here(module_path!(), "nvidia_decoder_after_restriction") { return; }
        assert!(restrict());
        let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
        if let Some(cuda) = env::var_os("CUDA_PATH") {
            dirs.push(PathBuf::from(cuda).join(r"bin\x64"));
        }
        // Check installation independently of the loader so a broken load cannot become a skip.
        use std::path::{Component, Prefix};
        dirs.retain(|dir| dir.is_absolute() && matches!(dir.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))));
        if !["cudart64_13.dll", "nvjpeg64_13.dll"].iter()
            .all(|name| dirs.iter().any(|dir| dir.join(name).is_file())) {
            eprintln!("Skipped NVIDIA context check (CUDA 13 toolkit absent)");
            return;
        }
        assert!(crate::NvjpegContext::new().is_some());
        eprintln!("NVIDIA decoder loaded after restriction");
    }
}