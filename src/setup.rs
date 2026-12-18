use crate::{NAME, browser};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    fs::{self, OpenOptions},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub const ASSET: &str = "Internet-Aura-Manager-Setup.exe";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINSTALL: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Internet Aura Manager";
const INSTALLED: &str = "Internet Aura Manager.exe";

fn isolated() -> bool {
    env::var_os("AURA_DATA_DIR").is_some()
}
fn location(root: &Path) -> Result<PathBuf> {
    let base = if isolated() {
        root.to_owned()
    } else {
        dirs::data_local_dir().context("Local AppData is unavailable")?
    };
    Ok(base.join("Programs").join(NAME).join(INSTALLED))
}
pub fn installed(root: &Path) -> bool {
    !browser::portable()
        && env::current_exe().is_ok_and(|exe| location(root).is_ok_and(|target| target == exe))
}
fn shortcut() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("AppData is unavailable")?
        .join(r"Microsoft\Windows\Start Menu\Programs\Internet Aura Manager.lnk"))
}

fn register(root: &Path, initial: bool) -> Result<()> {
    ensure!(installed(root), "Run setup from the downloaded installer");
    if isolated() {
        browser::stage(root)?;
        return Ok(());
    }
    let exe = location(root)?;
    if initial {
        browser::configure(root, true)?;
    } else {
        // Refresh files without enabling browser integration the user disabled.
        browser::refresh(root)?;
    }
    let link = shortcut()?;
    if initial || !link.exists() {
        fs::create_dir_all(link.parent().unwrap())?;
        // Paths are input data, never interpolated into the script.
        let result=Command::new(env::var_os("SystemRoot").map(PathBuf::from).context("Windows folder unavailable")?
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
            .env("AURA_LINK",link).env("AURA_EXE",&exe)
            .args(["-NoProfile","-NonInteractive","-Command",
            "$ErrorActionPreference='Stop'; $s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:AURA_LINK); $s.TargetPath=$env:AURA_EXE; $s.WorkingDirectory=[IO.Path]::GetDirectoryName($env:AURA_EXE); $s.IconLocation=$env:AURA_EXE+',0'; $s.Save()"])
            .creation_flags(0x08000000).status()?;
        ensure!(result.success(), "Could not create the Start menu shortcut");
    }
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(UNINSTALL)?
        .0;
    key.set_value("DisplayName", &NAME)?;
    key.set_value("DisplayVersion", &VERSION)?;
    key.set_value("Publisher", &"Sidhant")?;
    key.set_value("DisplayIcon", &exe.as_os_str())?;
    key.set_value("InstallLocation", &exe.parent().unwrap().as_os_str())?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)?;
    key.set_value(
        "UninstallString",
        &format!("\"{}\" --uninstall", exe.display()),
    )?;
    Ok(())
}
fn install(root: &Path, quiet: bool, skip_video_tools: bool) -> Result<()> {
    let target = location(root)?;
    let parent = target.parent().unwrap();
    fs::create_dir_all(parent)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("app.lock"))?;
    lock.try_lock()
        .context("Exit Internet Aura Manager from the tray before installing")?;
    if !installed(root) {
        let mut new = tempfile::Builder::new()
            .prefix("aura-setup-")
            .suffix(".exe")
            .tempfile_in(parent)?;
        std::io::copy(&mut fs::File::open(env::current_exe()?)?, new.as_file_mut())?;
        new.as_file().sync_all()?;
        new.persist(&target)
            .context("Could not replace the app. Close Internet Aura Manager and try again.")?;
    }
    let result = Command::new(&target).arg("--register-install").status()?;
    ensure!(
        result.success(),
        "Browser registration or Start menu setup failed"
    );
    drop(lock);
    let mut next = Command::new(target);
    if quiet {
        if !skip_video_tools && let Err(error) = install_video_tools(root, false) {
            eprintln!("{error:#}");
        }
    } else {
        next.arg("--welcome");
        if skip_video_tools {
            next.arg("--skip-video-tools");
        }
        next.spawn()?;
    }
    Ok(())
}

fn install_video_tools(root: &Path, refresh: bool) -> Result<PathBuf> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(crate::video_tools::install(root, refresh))
}

fn uninstall(root: &Path) -> Result<()> {
    ensure!(
        installed(root),
        "Uninstall is only available for an installed copy"
    );
    if !isolated() && rfd::MessageDialog::new().set_title(NAME)
        .set_description("Uninstall Internet Aura Manager and disconnect its browser bridge? Your downloads, queue, optional video tools and settings are kept. Remove the extension from each browser separately.")
        .set_buttons(rfd::MessageButtons::YesNo).show()!=rfd::MessageDialogResult::Yes {return Ok(())}
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(root.join("app.lock"))?;
    lock.try_lock()
        .context("Exit Internet Aura Manager from the tray before uninstalling")?;
    if !isolated() {
        if browser::enabled(root) {
            browser::configure(root, false)?;
        }
        let link = shortcut()?;
        if link.is_file() {
            fs::remove_file(link)?;
        }
        let registry = RegKey::predef(HKEY_CURRENT_USER);
        if registry.open_subkey(UNINSTALL).is_ok() {
            registry.delete_subkey(UNINSTALL)?;
        }
    }
    self_replace::self_delete()?;
    Ok(())
}

pub fn handle(args: &[String]) -> Result<bool> {
    let arg = args.first().map(String::as_str);
    let installer = env::current_exe()?
        .file_stem()
        .and_then(|v| v.to_str())
        .is_some_and(|s| {
            s.to_ascii_lowercase()
                .starts_with("internet-aura-manager-setup")
        });
    match arg {
        Some("--register-install") => register(&browser::root()?, true)?,
        Some("--finish-update") => register(&browser::root()?, false)?,
        Some("--uninstall") => uninstall(&browser::root()?)?,
        Some("--install-video-tools" | "--refresh-video-tools") => {
            let folder =
                install_video_tools(&browser::root()?, arg == Some("--refresh-video-tools"))?;
            println!("Video tools ready in {}", folder.display());
        }
        _ if installer || arg == Some("--install") => install(
            &browser::root()?,
            args.iter().any(|s| s == "--no-launch"),
            args.iter().any(|s| s == "--skip-video-tools"),
        )?,
        _ => return Ok(false),
    }
    Ok(true)
}

pub fn replace(root: &Path, update: crate::updates::Update) -> Result<()> {
    ensure!(installed(root), "Updates require the installed app");
    update.verify()?;
    let target = location(root)?;
    // Keep a separate, intact copy until the new executable has refreshed
    // its files. A failed filesystem operation must not strand an installation.
    let backup = tempfile::Builder::new()
        .prefix("aura-backup-")
        .tempfile_in(target.parent().unwrap())?
        .into_temp_path();
    fs::copy(&target, &backup)?;
    let result = apply(&target, &update);
    if let Err(e) = result {
        if let Err(restore) = backup.persist(&target) {
            let saved = restore.path.keep()?;
            bail!(
                "Update failed ({e}). Restore the previous application from {}",
                saved.display()
            );
        }
        let _ = Command::new(target).arg("--finish-update").status();
        return Err(e.context("The update failed. Restored the previous version."));
    }
    Ok(())
}
fn apply(target: &Path, update: &crate::updates::Update) -> Result<()> {
    self_replace::self_replace(update.path())?;
    update.verify_file(target)?;
    let ok = Command::new(target).arg("--finish-update").status()?;
    if !ok.success() {
        bail!("Could not refresh the browser files.")
    }
    Ok(())
}
