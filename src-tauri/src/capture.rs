//! A picture of one window, made with Windows Graphics Capture: the same system service that
//! recording programs use. The game itself is not touched, and other windows are never in the picture.

use base64::Engine;
use image::{codecs::jpeg::JpegEncoder, imageops, GrayImage, RgbImage};

/// Long side of the picture sent to the model: enough to read a scene, about 1200 tokens.
const LONG_SIDE: u32 = 1280;

pub struct Shot {
    /// JPEG in base64.
    pub jpeg: String,
    /// A tiny grey copy for telling whether anything has changed.
    pub print: Vec<u8>,
}

/// Size of the tiny copy.
const PRINT: (u32, u32) = (32, 18);

/// Mean brightness difference of two prints, 0..255.
pub fn difference(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 255.0;
    }
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as f32).sum::<f32>() / a.len() as f32
}

/// Nothing but one colour: a loading screen, or a game that cannot be captured.
/// The edges do not count, a window may have a title bar and a border.
pub fn is_blank(print: &[u8]) -> bool {
    let rows = print.chunks(PRINT.0 as usize).take(PRINT.1 as usize - 1).skip(2);
    let (low, high) = rows.flat_map(|r| &r[1..r.len() - 1]).fold((255u8, 0u8), |(l, h), p| (l.min(*p), h.max(*p)));
    high.saturating_sub(low) < 8
}

/// `bgra` has four bytes per pixel and no padding.
fn pack(bgra: &[u8], width: u32, height: u32) -> Result<Shot, String> {
    let rgb: Vec<u8> = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let full = RgbImage::from_raw(width, height, rgb).ok_or("Снимок окна повреждён")?;
    let scale = (LONG_SIDE as f32 / width.max(height) as f32).min(1.0);
    let side = |n: u32| ((n as f32 * scale) as u32).max(1);
    let small = imageops::thumbnail(&full, side(width), side(height));
    let grey: GrayImage = imageops::grayscale(&imageops::thumbnail(&small, PRINT.0, PRINT.1));
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&small).map_err(|e| e.to_string())?;
    Ok(Shot { jpeg: base64::engine::general_purpose::STANDARD.encode(jpeg), print: grey.into_raw() })
}

/// Blocks for up to about two seconds.
pub fn window(handle: isize) -> Result<Shot, String> {
    // Its own thread, because the capture service wants COM set up in its own way.
    let (bgra, width, height) = std::thread::spawn(move || system::grab(handle))
        .join()
        .map_err(|_| "Снимок окна не удался".to_string())??;
    pack(&bgra, width, height)
}

#[cfg(windows)]
mod system {
    use std::time::{Duration, Instant};
    use windows::{
        core::{factory, Interface},
        Graphics::{
            Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
            DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        },
        Win32::{
            Foundation::{HMODULE, HWND},
            Graphics::{
                Direct3D::D3D_DRIVER_TYPE_HARDWARE,
                Direct3D11::{
                    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                    D3D11_USAGE_STAGING,
                },
                Dxgi::IDXGIDevice,
            },
            System::WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RoInitialize, RO_INIT_MULTITHREADED,
            },
        },
    };

    type Pixels = (Vec<u8>, u32, u32);

    pub fn grab(handle: isize) -> Result<Pixels, String> {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err("Эта версия Windows не умеет снимать отдельные окна (нужна Windows 10 1903 или новее).".into());
        }
        grab_inner(handle)
            .map_err(|e| format!("Не удалось снять окно игры: {}", e.message()))?
            .ok_or_else(|| "Игра не отдала картинку. Попробуйте режим «окно без рамки».".into())
    }

    fn grab_inner(handle: isize) -> windows::core::Result<Option<Pixels>> {
        unsafe {
            let (mut device, mut context): (Option<ID3D11Device>, Option<ID3D11DeviceContext>) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (Some(device), Some(context)) = (device, context) else { return Ok(None) };
            let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForWindow(HWND(handle as *mut _))?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, item.Size()?)?;
            let session = pool.CreateCaptureSession(&item)?;
            // Older Windows 10 lacks these switches; there a thin yellow frame shows for a moment.
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture()?;
            let started = Instant::now();
            let frame = loop {
                match pool.TryGetNextFrame() {
                    Ok(frame) => break Some(frame),
                    Err(_) if started.elapsed() < Duration::from_millis(1500) => std::thread::sleep(Duration::from_millis(10)),
                    Err(_) => break None,
                }
            };
            let pixels = match &frame {
                Some(frame) => {
                    let texture: ID3D11Texture2D = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
                    read(&device, &context, &texture).map(Some)
                }
                None => Ok(None),
            };
            let _ = session.Close();
            let _ = pool.Close();
            pixels
        }
    }

    unsafe fn read(device: &ID3D11Device, context: &ID3D11DeviceContext, texture: &ID3D11Texture2D) -> windows::core::Result<Pixels> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut copy: Option<ID3D11Texture2D> = None;
        device.CreateTexture2D(&desc, None, Some(&mut copy))?;
        let copy = copy.expect("created above");
        context.CopyResource(&copy, texture);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let row = desc.Width as usize * 4;
        let mut out = Vec::with_capacity(row * desc.Height as usize);
        for y in 0..desc.Height as usize {
            out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(y * map.RowPitch as usize), row));
        }
        context.Unmap(&copy, 0);
        Ok((out, desc.Width, desc.Height))
    }
}

#[cfg(not(windows))]
mod system {
    pub fn grab(_: isize) -> Result<(Vec<u8>, u32, u32), String> {
        Err("Смотреть на игру Lumi умеет только в Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_shrunk_and_compared() {
        let paint = |f: &dyn Fn(u32, u32) -> u8| (0..1440).flat_map(|y| (0..2560).map(move |x| (x, y))).flat_map(|(x, y)| [f(x, y), f(x, y), f(x, y), 255]).collect::<Vec<u8>>();
        let a = pack(&paint(&|x, _| (x / 10) as u8), 2560, 1440).unwrap();
        let b = pack(&paint(&|x, _| (x / 10) as u8 ^ 1), 2560, 1440).unwrap();
        let c = pack(&paint(&|_, y| (y / 6) as u8), 2560, 1440).unwrap();
        let jpeg = base64::engine::general_purpose::STANDARD.decode(&a.jpeg).unwrap();
        let size = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((size.width(), size.height()), (1280, 720));
        assert!(difference(&a.print, &b.print) < 2.0 && difference(&a.print, &c.print) > 20.0);
        assert!(!is_blank(&a.print) && is_blank(&pack(&paint(&|_, _| 3), 2560, 1440).unwrap().print));
        let titled = pack(&paint(&|x, y| if y < 90 || x > 2530 { 255 } else { 0 }), 2560, 1440).unwrap();
        assert!(is_blank(&titled.print));
        assert_eq!(difference(&a.print, &[]), 255.0);
    }
}
