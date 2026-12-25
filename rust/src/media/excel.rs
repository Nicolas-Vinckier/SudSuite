//! Sud Excel to PDF : exporte des tableurs, une page par feuille.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use clap::{Parser, ValueEnum};

use super::image::extension;
use crate::core::console::{ask_path, parse_args, print_banner};
use crate::core::files::{
    clean_input_path, collect_files, expand_user, move_file, reason, resolve, unique_path,
    TemporaryFolder,
};
use crate::core::interrupt;
use crate::core::output;
use crate::core::process;
use crate::core::stage::{self, Place, Way};

pub const EXTENSIONS: [&str; 4] = ["xls", "xlsx", "xlsm", "ods"];
const PDF_FILTER: &str =
    r#"pdf:calc_pdf_Export:{"SinglePageSheets":{"type":"boolean","value":"true"}}"#;

/// Les chemins passent par l'environnement : aucun nom de fichier n'est
/// interprété comme du code. Les macros sont bloquées, et le mot de passe
/// factice évite qu'un fichier protégé attende une saisie invisible.
const EXCEL_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
$excel = $null
$workbook = $null
try {
    $excel = New-Object -ComObject Excel.Application
    $excel.Visible = $false
    $excel.DisplayAlerts = $false
    $excel.AutomationSecurity = 3
    $api = Add-Type -PassThru -Namespace Sud -Name Window -MemberDefinition '[DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr window, out int id);'
    $id = 0
    [void]$api::GetWindowThreadProcessId([IntPtr]$excel.Hwnd, [ref]$id)
    [IO.File]::WriteAllText($env:SUD_ID, $id)
    $workbook = $excel.Workbooks.Open($env:SUD_SOURCE, 0, $true, 5, 'sudsuite')
    foreach ($sheet in $workbook.Worksheets) {
        $sheet.PageSetup.Zoom = $false
        $sheet.PageSetup.FitToPagesWide = 1
        $sheet.PageSetup.FitToPagesTall = 1
    }
    $workbook.ExportAsFixedFormat(0, $env:SUD_OUTPUT, 0, $true, $false)
}
catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
}
finally {
    if ($workbook -ne $null) { $workbook.Close($false) }
    if ($excel -ne $null) { $excel.Quit() }
}
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Backend {
    Auto,
    Excel,
    Libreoffice,
}

#[derive(Parser)]
#[command(about = "Convertit des tableurs en PDF, avec une page par feuille.")]
struct Cli {
    /// Tableurs ou dossiers
    paths: Vec<String>,
    /// Dossier de sortie
    #[arg(short, long)]
    output: Option<String>,
    /// Chemin vers l'exécutable LibreOffice
    #[arg(long)]
    soffice: Option<String>,
    /// Moteur d'export ; auto essaie Excel puis LibreOffice
    #[arg(long, value_enum, default_value = "auto")]
    backend: Backend,
    /// Délai maximum par fichier, en secondes
    #[arg(long, default_value_t = 300, value_parser = clap::value_parser!(u64).range(1..))]
    timeout: u64,
}

struct Converter {
    backend: Backend,
    soffice: Option<PathBuf>,
    timeout: Duration,
}

impl Converter {
    /// Exporte dans un dossier temporaire : jamais de PDF incomplet en sortie.
    fn convert(&self, source: &Path, target: &Path) -> io::Result<()> {
        let temporary = TemporaryFolder::new(&std::env::temp_dir())?;
        let generated = match self.backend {
            Backend::Excel => self.excel(source, temporary.path())?,
            Backend::Libreoffice => self.libreoffice(source, temporary.path())?,
            Backend::Auto if cfg!(windows) => match self.excel(source, temporary.path()) {
                Ok(generated) => generated,
                Err(error) if interrupt::requested() => return Err(error),
                Err(excel) => self
                    .libreoffice(source, temporary.path())
                    .map_err(|error| {
                        io::Error::other(format!("Excel : {excel} ; LibreOffice : {error}"))
                    })?,
            },
            Backend::Auto => self.libreoffice(source, temporary.path())?,
        };
        move_file(&generated, target)
    }

    fn excel(&self, source: &Path, folder: &Path) -> io::Result<PathBuf> {
        let generated = folder.join("excel.pdf");
        let id = folder.join("excel.id");
        let mut command = process::command("powershell");
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", EXCEL_SCRIPT])
            .env("SUD_SOURCE", source)
            .env("SUD_OUTPUT", &generated)
            .env("SUD_ID", &id);
        let result = self.export(&mut command, &generated);
        if let (Err(error), Ok(id)) = (&result, fs::read_to_string(&id)) {
            // PowerShell arrêté de force laisse son Excel invisible ouvert.
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
            ) {
                process::stop_tree(id);
            }
        }
        result.map(|()| generated)
    }

    fn libreoffice(&self, source: &Path, folder: &Path) -> io::Result<PathBuf> {
        let Some(program) = &self.soffice else {
            return Err(io::Error::other(
                "introuvable, installez-le ou utilisez --soffice",
            ));
        };
        let export = folder.join("export");
        // Un profil séparé fonctionne même si LibreOffice est déjà ouvert.
        let profile = file_url(&folder.join("profil"));
        let mut command = process::command(program);
        command
            .args(["--headless", "--nologo", "--nodefault", "--norestore"])
            .arg(format!("-env:UserInstallation={profile}"))
            .args(["--convert-to", PDF_FILTER, "--outdir"])
            .arg(&export)
            .arg(source);
        let generated = export.join(source.with_extension("pdf").file_name().unwrap_or_default());
        self.export(&mut command, &generated).map(|()| generated)
    }

    fn export(&self, command: &mut Command, generated: &Path) -> io::Result<()> {
        let output = process::run(command, self.timeout)?;
        if output.status.success() && generated.is_file() {
            Ok(())
        } else {
            Err(io::Error::other(process::failure(&output)))
        }
    }
}

/// Vrai si un logiciel peut faire la conversion sur ce PC.
pub fn is_available() -> bool {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_CLASSES_ROOT, RegKey};
        if RegKey::predef(HKEY_CLASSES_ROOT)
            .open_subkey("Excel.Application")
            .is_ok()
        {
            return true;
        }
    }
    process::find_program(&["soffice", "libreoffice"], &["LibreOffice/program"]).is_some()
}

fn file_url(path: &Path) -> String {
    let mut url = "file://".to_string();
    let path = path.to_string_lossy().replace('\\', "/");
    if !path.starts_with('/') {
        url.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            url += &format!("%{byte:02X}");
        }
    }
    url
}

pub fn run(arguments: &[String]) -> io::Result<u8> {
    print_banner("SudExcel2PDF");
    let cli: Cli = match parse_args("excel2pdf", arguments) {
        Ok(cli) => cli,
        Err(code) => return Ok(code),
    };
    let mut paths = cli.paths;
    if paths.is_empty() {
        match ask_path("Tableur ou dossier", "📊 Tableur ou dossier", Place::Any)? {
            Some(path) => paths.push(path),
            None => return Ok(0),
        }
    }
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|path| expand_user(&clean_input_path(path)))
        .collect();
    for path in paths.iter().filter(|path| !path.exists()) {
        say!("⚠️ Introuvable : {}", path.display());
    }
    let mut files = collect_files(&paths);
    files.retain(|path| {
        // `~$nom.xlsx` est le verrou d'un classeur ouvert, pas un tableur.
        let locked = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("~$"));
        EXTENSIONS.contains(&&*extension(path)) && !locked
    });
    let Some(first) = files.first() else {
        say!("❌ Aucun tableur Excel ou LibreOffice trouvé.");
        return Ok(1);
    };
    let soffice = match &cli.soffice {
        Some(path) => {
            let program = expand_user(&clean_input_path(path));
            if !program.is_file() {
                say!("❌ Exécutable LibreOffice introuvable : {path}");
                return Ok(2);
            }
            Some(program)
        }
        None => process::find_program(&["soffice", "libreoffice"], &["LibreOffice/program"]),
    };
    let folder = resolve(&match &cli.output {
        Some(path) => expand_user(&clean_input_path(path)),
        None => output::folder("Tableurs en PDF").unwrap_or_else(|| {
            let stem = first.file_stem().unwrap_or_default().to_string_lossy();
            first.with_file_name(format!("{stem}_pdf"))
        }),
    })?;
    fs::create_dir_all(&folder)?;
    say!(
        "📊 Conversion de {} tableur(s) vers : {}",
        files.len(),
        folder.display()
    );

    let converter = Converter {
        backend: cli.backend,
        soffice,
        timeout: Duration::from_secs(cli.timeout),
    };
    let _guard = interrupt::guard();
    let mut converted = 0;
    let mut errors = 0;
    for path in &files {
        if interrupt::requested() {
            break;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        stage::status(&format!("Conversion de {name}..."));
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let target = unique_path(&folder.join(format!("{stem}.pdf")));
        match resolve(path).and_then(|source| converter.convert(&source, &target)) {
            Ok(()) => {
                converted += 1;
                let target = target.file_name().unwrap_or_default().to_string_lossy();
                say!("✅ {name} → {target}");
                stage::deed(Way::Done, &name, &target, 0);
            }
            Err(error) => {
                errors += 1;
                say!("❌ {name} : {error}");
                stage::deed(Way::Failed, &name, &reason(&error), 0);
            }
        }
    }
    let line = "=".repeat(45);
    say!("\n{line}\n📄 PDF créés : {converted}/{}", files.len());
    if errors > 0 {
        say!("⚠️  Erreurs : {errors}");
    }
    say!("📂 Sortie : {}\n{line}", folder.display());
    Ok(if interrupt::requested() {
        130
    } else {
        u8::from(errors > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse_du_profil() {
        assert_eq!(file_url(Path::new("C:\\a b\\é")), "file:///C:/a%20b/%C3%A9");
        assert_eq!(file_url(Path::new("/tmp/x")), "file:///tmp/x");
    }
}
