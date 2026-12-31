use super::*;

impl Vault {
    pub(super) fn export(&self, directory: &str) -> Result<Value> {
        let directory = Path::new(directory);
        ensure!(
            directory.is_absolute() && directory.is_dir(),
            t("Select a folder outside the vault.")
        );
        let parent = directory.canonicalize()?;
        // The destination may point back into the source via a mount or an alias.
        let root = same_file::Handle::from_path(&self.root)?;
        let state = same_file::Handle::from_path(&self.state)?;
        for path in parent.ancestors() {
            let ancestor = same_file::Handle::from_path(path)?;
            ensure!(
                ancestor != root && ancestor != state,
                t("Select a folder outside the vault.")
            );
        }
        let prefix = self
            .root
            .file_name()
            .and_then(|p| p.to_str())
            .filter(|p| safe_component(p) && p.len() < 160)
            .unwrap_or("Sanukite");
        let _lock = self.lock()?;
        let staged = tempfile::Builder::new()
            .prefix(&format!("{prefix}-"))
            .rand_bytes(8)
            .tempdir_in(&parent)?;
        let mut count = 0_u64;
        let mut size = 0_u64;
        let mut buffer = vec![0; 128 * 1024];
        // Include local-only assets and empty folders. Private metadata and links
        // must never pull credentials or files outside this vault into an export.
        for entry in WalkDir::new(&self.root)
            .min_depth(1)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                !e.file_name().to_string_lossy().starts_with('.') && !e.file_type().is_symlink()
            })
        {
            let entry = entry?;
            let info = entry.metadata()?;
            check_entry(&info)?;
            let relative = self.relative_path(entry.path())?;
            let path = self.walk_as(&relative, false, info.is_dir())?;
            let copy = staged.path().join(&relative);
            if info.is_dir() {
                fs::create_dir(copy)?;
                continue;
            }
            let mut source = File::open(&path)?;
            let mut writer = File::create_new(&copy)?;
            let mut digest = Sha256::new();
            let mut len = 0_u64;
            loop {
                let n = source.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                digest.update(&buffer[..n]);
                writer.write_all(&buffer[..n])?;
                len += n as u64;
            }
            writer.sync_all()?;
            drop(writer);
            let mut check = File::open(&copy)?;
            let mut actual = Sha256::new();
            std::io::copy(&mut check, &mut actual)?;
            let after = fs::symlink_metadata(path)?;
            check_entry(&after)?;
            ensure!(
                info.len() == len
                    && after.len() == len
                    && info.modified()? == after.modified()?
                    && actual.finalize() == digest.finalize(),
                tr!("Could not verify the exported file: {0}", relative)
            );
            count += 1;
            size = size
                .checked_add(len)
                .context(t("Cannot calculate storage usage."))?;
        }
        let folder = staged.keep();
        Ok(
            json!({"folder":folder.file_name().unwrap().to_string_lossy(),"files":count,"bytes":size}),
        )
    }
}
