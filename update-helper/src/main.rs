//! Proceso auxiliar independiente para la instalación silenciosa de
//! actualizaciones -- ver src-tauri/src/updater.rs para el porqué.
//!
//! La app principal tiene que cerrarse del todo antes de que el instalador
//! pueda reemplazar sus propios archivos, así que no hay forma de que SU
//! ventana se quede visible durante el tramo real de instalación. Este
//! proceso, deliberadamente separado y sin ninguna dependencia de la carpeta
//! de instalación que se está reemplazando, cubre exactamente ese tramo:
//! espera a que la app principal termine de cerrarse, corre el instalador y se
//! cierra solo -- NO relanza la app: eso ya lo hace el propio instalador (ver
//! [Run]/InstalacionSilenciosa en installer/setup_rust.iss). Si este helper
//! TAMBIÉN la relanzara, quedarían dos instancias abiertas.
//!
//! A propósito usa solo la API nativa de Windows (sin WebView ni ningún
//! framework): arranca casi al instante, que es justo lo que se busca para que
//! la espera no se sienta "colgada".
//!
//! Uso:
//!     ControlPasesSESEQ_UpdateHelper.exe --installer <ruta.exe> [--wait-pid <pid>]
#![windows_subsystem = "windows"]

use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;

// Mismo lenguaje visual que el resto de la app: acento azul, tarjeta oscura.
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}
const FONDO: u32 = rgb(30, 30, 32);
const TEXTO: u32 = rgb(242, 242, 247);
const SUBTEXTO: u32 = rgb(152, 152, 159);
const ACENTO: u32 = rgb(10, 132, 255);
const PISTA: u32 = rgb(55, 55, 58);

const ANCHO: i32 = 300;
const ALTO: i32 = 168;

static ANGULO: AtomicI32 = AtomicI32::new(0);
static ESCALA_X100: AtomicI32 = AtomicI32::new(100);

fn px(v: f64) -> i32 {
    (v * ESCALA_X100.load(Ordering::Relaxed) as f64 / 100.0).round() as i32
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn log(mensaje: &str) {
    let base = std::env::var_os("CONTROL_PASES_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|b| PathBuf::from(b).join("ControlPasesSESEQ")));
    let Some(dir) = base else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("startup.log")) {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[epoch {t}] {mensaje}");
    }
}

/// Bloquea hasta que el proceso `pid` (la app principal, ya cerrando) termine
/// de verdad -- sin esto, el instalador podría toparse con archivos que ese
/// proceso todavía tiene abiertos.
fn esperar_a_que_termine(pid: u32, timeout_ms: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return; // ya no existe: nada que esperar
        }
        WaitForSingleObject(h, timeout_ms);
        CloseHandle(h);
    }
}

fn trabajo_de_fondo(hwnd: usize, instalador: String, pid: Option<u32>) {
    if let Some(pid) = pid {
        log(&format!("update_helper: esperando a que termine pid={pid}"));
        esperar_a_que_termine(pid, 15_000);
    }
    log(&format!("update_helper: corriendo instalador ({instalador})"));
    match std::process::Command::new(&instalador)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
    {
        Ok(mut hijo) => {
            // Espera hasta 120 s. A diferencia de la versión Python (que mataba
            // al instalador pasado ese tiempo), aquí NO se lo interrumpe: un
            // instalador a medias es peor que una ventana de progreso que se
            // cierra antes de tiempo.
            let inicio = std::time::Instant::now();
            loop {
                match hijo.try_wait() {
                    Ok(Some(estado)) => {
                        log(&format!("update_helper: instalador terminó, returncode={:?}", estado.code()));
                        break;
                    }
                    Ok(None) if inicio.elapsed().as_secs() >= 120 => {
                        log("update_helper: el instalador sigue corriendo tras 120 s; se cierra la ventana de progreso");
                        break;
                    }
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
                    Err(e) => {
                        log(&format!("update_helper: error esperando al instalador -> {e}"));
                        break;
                    }
                }
            }
        }
        Err(e) => log(&format!("update_helper: excepción corriendo el instalador -> {e}")),
    }
    unsafe {
        PostMessageW(hwnd as HWND, WM_CLOSE, 0, 0);
    }
}

unsafe fn dibujar(hdc: HDC) {
    let (w, h) = (px(ANCHO as f64), px(ALTO as f64));
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let viejo_bmp = SelectObject(mem, bmp);

    let fondo = CreateSolidBrush(FONDO);
    let rect = RECT { left: 0, top: 0, right: w, bottom: h };
    FillRect(mem, &rect, fondo);
    DeleteObject(fondo);

    // Spinner: pista completa + arco de acento de 100° que gira.
    let (cx, cy, radio) = (px(150.0), px(42.0), px(18.0));
    let grosor = px(3.5).max(2);
    let pincel = LOGBRUSH { lbStyle: BS_SOLID, lbColor: PISTA, lbHatch: 0 };
    let lapiz_pista = ExtCreatePen((PS_GEOMETRIC | PS_SOLID) as u32, grosor as u32, &pincel, 0, null());
    let viejo_lapiz = SelectObject(mem, lapiz_pista);
    let viejo_brocha = SelectObject(mem, GetStockObject(NULL_BRUSH));
    Ellipse(mem, cx - radio, cy - radio, cx + radio, cy + radio);

    let pincel_acento = LOGBRUSH { lbStyle: BS_SOLID, lbColor: ACENTO, lbHatch: 0 };
    let lapiz_acento = ExtCreatePen((PS_GEOMETRIC | PS_SOLID | PS_ENDCAP_ROUND) as u32, grosor as u32, &pincel_acento, 0, null());
    SelectObject(mem, lapiz_acento);
    let a0 = -(ANGULO.load(Ordering::Relaxed) as f64).to_radians();
    let a1 = a0 + 100f64.to_radians();
    let punto = |a: f64| (cx + (radio as f64 * a.cos()).round() as i32, cy - (radio as f64 * a.sin()).round() as i32);
    let (xs, ys) = punto(a0);
    let (xe, ye) = punto(a1);
    Arc(mem, cx - radio, cy - radio, cx + radio, cy + radio, xs, ys, xe, ye);
    SelectObject(mem, viejo_lapiz);
    SelectObject(mem, viejo_brocha);
    DeleteObject(lapiz_pista);
    DeleteObject(lapiz_acento);

    // Texto.
    SetBkMode(mem, TRANSPARENT as i32);
    let fuente = |alto: i32, peso: i32| {
        CreateFontW(
            -alto, 0, 0, 0, peso, 0, 0, 0, 1, 0, 0, CLEARTYPE_QUALITY as u32, 0,
            wide("Segoe UI").as_ptr(),
        )
    };
    let f_titulo = fuente(px(15.0), 700);
    let f_sub = fuente(px(11.0), 400);

    let viejo_fuente = SelectObject(mem, f_titulo);
    SetTextColor(mem, TEXTO);
    let mut r_titulo = RECT { left: px(24.0), top: px(76.0), right: w - px(24.0), bottom: px(98.0) };
    DrawTextW(mem, wide("Actualizando…").as_ptr(), -1, &mut r_titulo, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

    SelectObject(mem, f_sub);
    SetTextColor(mem, SUBTEXTO);
    let mut r_sub = RECT { left: px(24.0), top: px(103.0), right: w - px(24.0), bottom: h - px(22.0) };
    DrawTextW(
        mem,
        wide("Control de Pases e Incidencias SESEQ\nesto tomará solo un momento").as_ptr(),
        -1,
        &mut r_sub,
        DT_CENTER | DT_WORDBREAK,
    );
    SelectObject(mem, viejo_fuente);
    DeleteObject(f_titulo);
    DeleteObject(f_sub);

    BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, viejo_bmp);
    DeleteObject(bmp);
    DeleteDC(mem);
}

unsafe extern "system" fn proc_ventana(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            ANGULO.store((ANGULO.load(Ordering::Relaxed) + 6) % 360, Ordering::Relaxed);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            dibujar(hdc);
            EndPaint(hwnd, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn main() {
    let mut instalador: Option<String> = None;
    let mut pid: Option<u32> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--installer" => instalador = args.next(),
            "--wait-pid" => pid = args.next().and_then(|v| v.parse().ok()),
            _ => {}
        }
    }
    let Some(instalador) = instalador else {
        log("update_helper: falta --installer");
        std::process::exit(2);
    };
    log(&format!("update_helper: iniciado (installer={instalador:?}, wait_pid={pid:?})"));

    unsafe {
        SetProcessDPIAware();
        let pantalla = GetDC(null_mut());
        let dpi = GetDeviceCaps(pantalla, LOGPIXELSX as i32);
        ReleaseDC(null_mut(), pantalla);
        ESCALA_X100.store((dpi * 100 / 96).max(100), Ordering::Relaxed);

        let instancia = GetModuleHandleW(null());
        let clase = wide("ControlPasesSESEQ_UpdateHelper");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_ventana),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instancia,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: clase.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);

        let (w, h) = (px(ANCHO as f64), px(ALTO as f64));
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            clase.as_ptr(),
            wide("Actualizando…").as_ptr(),
            WS_POPUP,
            x, y, w, h,
            null_mut(), null_mut(), instancia, null(),
        );
        if hwnd.is_null() {
            log("update_helper: no se pudo crear la ventana; se instala sin ventana de progreso");
            trabajo_de_fondo(0, instalador, pid);
            return;
        }
        // Esquinas redondeadas (radio 20 en la versión original).
        SetWindowRgn(hwnd, CreateRoundRectRgn(0, 0, w + 1, h + 1, px(40.0), px(40.0)), 1);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, 1, 16, None);

        let hwnd_usize = hwnd as usize;
        std::thread::spawn(move || trabajo_de_fondo(hwnd_usize, instalador, pid));

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    log("update_helper: terminó");
}
