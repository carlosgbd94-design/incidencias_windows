; Script de Inno Setup para la versión Rust (Tauri) de Control de Pases e
; Incidencias SESEQ. Compilar con ISCC.exe una vez generado el release:
;   cargo build --release --features custom-protocol
;   ISCC installer\setup_rust.iss
;
; Instala por usuario (sin requerir permisos de administrador), ya que es una
; herramienta personal de un trabajador y no siempre habrá permisos de admin
; en el equipo de la dependencia.
;
; Usa el MISMO AppId que setup.iss (versión Python): instalar esta versión
; encima de una instalación de la anterior la reemplaza en el mismo lugar,
; conservando accesos directos y la base de datos del usuario.

#define MyAppName "Control de Pases e Incidencias SESEQ"
#define MyAppVersion "1.8.1"
#define MyAppPublisher "SESEQ - Direccion de Recursos Humanos"
#define MyAppExeName "ControlPasesSESEQ.exe"

[Setup]
AppId={{B7B6C6F0-6C2E-4C9B-9C7E-CONTROLPASESSESEQ}}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
VersionInfoVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\ControlPasesSESEQ
DefaultGroupName={#MyAppName}
PrivilegesRequired=lowest
OutputBaseFilename=ControlPasesSESEQ_Setup
OutputDir=..\dist_installer
Compression=lzma
SolidCompression=yes
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
DisableProgramGroupPage=yes
ArchitecturesInstallIn64BitMode=x64compatible
; Si la app sigue abierta de una instalación previa, cerrarla automáticamente
; en vez de fallar al sobrescribir el .exe.
CloseApplications=force
RestartApplications=no

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "Crear un acceso directo en el Escritorio"; GroupDescription: "Accesos directos:"

[InstallDelete]
; Al instalar encima de la versión Python (PyInstaller onedir), quitar su
; carpeta de runtime (_internal\: Python, Qt y Chromium, cientos de MB) que la
; versión Rust ya no usa.
Type: filesandordirs; Name: "{app}\_internal"

[Files]
Source: "..\target\release\ControlPasesSESEQ.exe"; DestDir: "{app}"; Flags: ignoreversion
; Proceso auxiliar de actualización (ver update-helper\ y src-tauri\src\updater.rs)
; -- en subcarpeta propia porque, al actualizar, la app lo copia entero fuera de
; {app} antes de lanzarlo (así Inno Setup puede reemplazar esta carpeta sin
; chocar con el helper corriendo desde dentro).
Source: "..\target\release\ControlPasesSESEQ_UpdateHelper.exe"; DestDir: "{app}\updater"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\Desinstalar {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Abrir {#MyAppName}"; Flags: nowait postinstall skipifsilent
; La actualización automática instala con /VERYSILENT, que "skipifsilent" de la
; línea de arriba omite a propósito. Pero la actualización automática SÍ debe
; reabrir la app sola -- de ahí esta segunda entrada, que solo corre cuando
; WizardSilent() es verdadero.
Filename: "{app}\{#MyAppExeName}"; Flags: nowait; Check: InstalacionSilenciosa

[Code]
function InstalacionSilenciosa(): Boolean;
begin
  Result := WizardSilent;
end;

// La interfaz usa el WebView2 Runtime de Microsoft (viene incluido en Windows 11
// y se distribuye con las actualizaciones de Windows 10). Se busca su registro
// de instalación, por equipo o por usuario.
function WebView2Instalado(): Boolean;
var
  Version: String;
begin
  Result :=
    (RegQueryStringValue(HKLM32, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'));
end;

function InitializeSetup(): Boolean;
begin
  Result := True;
  // En una actualización silenciosa no se muestra ningún cuadro de diálogo.
  if (not WizardSilent) and (not WebView2Instalado()) then
  begin
    MsgBox('Esta aplicación necesita "Microsoft Edge WebView2 Runtime", que no se encontró en este equipo.' + #13#10 + #13#10 +
           'Instálalo desde https://developer.microsoft.com/microsoft-edge/webview2/ (versión "Evergreen Bootstrapper") y vuelve a ejecutar este instalador.',
           mbError, MB_OK);
    Result := False;
  end;
end;
