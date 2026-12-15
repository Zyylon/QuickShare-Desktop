use anyhow::Result;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const FILE_SHELL_KEY: &str = r"Software\Classes\*\shell\QuickShare";
const DIR_SHELL_KEY: &str = r"Software\Classes\Directory\shell\QuickShare";

/// Installs the Windows Explorer right-click `"Send with Quick Share"` context menu
/// under `HKEY_CURRENT_USER` (no administrator privileges required).
pub fn install_context_menu() -> Result<()> {
    let exe = std::env::current_exe()?;
    let exe_str = exe.display().to_string();
    let command_value = format!("\"{exe_str}\" send \"%1\"");

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for base in [FILE_SHELL_KEY, DIR_SHELL_KEY] {
        let (shell_key, _) = hkcu.create_subkey(base)?;
        shell_key.set_value("", &"Send with Quick Share")?;
        shell_key.set_value("Icon", &exe_str)?;

        let (cmd_key, _) = shell_key.create_subkey("command")?;
        cmd_key.set_value("", &command_value)?;
    }
    Ok(())
}

/// Removes the Windows Explorer right-click `"Send with Quick Share"` context menu.
pub fn uninstall_context_menu() -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(FILE_SHELL_KEY);
    let _ = hkcu.delete_subkey_all(DIR_SHELL_KEY);
    Ok(())
}
