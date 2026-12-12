//! The native decoder holds an immutable view into the owned clip until it closes.
use std::{
    ffi::{c_char, c_int, c_void, CStr},
    ptr::{self, NonNull},
    slice,
};

const MAX_INPUT: usize = 128 * 1024 * 1024;
const MAX_PIXELS: usize = 4096 * 2160;

unsafe extern "C" {
    fn r2m_video_open(
        data: *const u8,
        size: i64,
        webm: c_int,
        duration_ms: *mut f64,
        error: *mut c_int,
    ) -> *mut c_void;
    fn r2m_video_close(video: *mut c_void);
    fn r2m_video_frame(
        video: *mut c_void,
        position_ms: f64,
        rgba: *mut *const u8,
        width: *mut c_int,
        height: *mut c_int,
        stride: *mut c_int,
        pts_ms: *mut f64,
    ) -> c_int;
    fn r2m_video_error(code: c_int, message: *mut c_char, size: usize) -> c_int;
}

pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub timestamp_ms: f64,
    pub rgba: Vec<u8>,
}

pub struct Video {
    handle: NonNull<c_void>,
    _input: Vec<u8>,
    duration_ms: f64,
}

impl Video {
    pub fn open(input: Vec<u8>) -> Result<Self, String> {
        if input.len() > MAX_INPUT {
            return Err("Video clip exceeds the media read budget".into());
        }
        let webm = input.starts_with(b"\x1a\x45\xdf\xa3");
        if !webm && input.get(4..8) != Some(b"ftyp") {
            return Err("Expected a WebM or MP4 game video".into());
        }
        let mut duration_ms = 0.0;
        let mut code = 0;
        // The decoder reads the allocation in place. Moving this Vec does not move its bytes.
        let handle = unsafe {
            r2m_video_open(
                input.as_ptr(),
                input.len() as i64,
                i32::from(webm),
                &mut duration_ms,
                &mut code,
            )
        };
        let handle = NonNull::new(handle).ok_or_else(|| error("Open game video", code))?;
        Ok(Self {
            handle,
            _input: input,
            duration_ms,
        })
    }

    pub fn duration_ms(&self) -> f64 {
        self.duration_ms
    }

    pub fn frame_at(&mut self, position_ms: f64) -> Result<Option<Frame>, String> {
        if !position_ms.is_finite() {
            return Err("Invalid video position".into());
        }
        let position_ms = position_ms.clamp(0.0, self.duration_ms);
        let mut rgba = ptr::null();
        let (mut width, mut height, mut stride, mut timestamp_ms) = (0, 0, 0, 0.0);
        let code = unsafe {
            r2m_video_frame(
                self.handle.as_ptr(),
                position_ms,
                &mut rgba,
                &mut width,
                &mut height,
                &mut stride,
                &mut timestamp_ms,
            )
        };
        if code < 0 {
            return Err(error("Decode game video", code));
        }
        if code == 0 {
            return Ok(None);
        }
        if rgba.is_null() || width <= 0 || height <= 0 || stride <= 0 || !timestamp_ms.is_finite() {
            return Err("Invalid decoded video frame".into());
        }
        let (width, height, stride) = (width as usize, height as usize, stride as usize);
        let row = width
            .checked_mul(4)
            .filter(|&n| n <= stride)
            .ok_or("Invalid video stride")?;
        let length = stride
            .checked_mul(height)
            .filter(|&n| n <= MAX_PIXELS * 8)
            .ok_or("Video stride exceeds the frame budget")?;
        let visible = row
            .checked_mul(height)
            .filter(|&n| n <= MAX_PIXELS * 4)
            .ok_or("Video dimensions exceed the frame budget")?;
        // The native RGBA buffer remains live until the next decoder operation.
        let decoded = unsafe { slice::from_raw_parts(rgba, length) };
        let mut pixels = Vec::with_capacity(visible);
        for source in decoded.chunks_exact(stride) {
            pixels.extend_from_slice(&source[..row]);
        }
        Ok(Some(Frame {
            width,
            height,
            timestamp_ms,
            rgba: pixels,
        }))
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // Close the custom AVIO context before its backing allocation is freed.
        unsafe { r2m_video_close(self.handle.as_ptr()) };
    }
}

fn error(context: &str, code: c_int) -> String {
    let mut message = [0 as c_char; 128];
    unsafe {
        r2m_video_error(code, message.as_mut_ptr(), message.len());
        format!(
            "{context}: {}",
            CStr::from_ptr(message.as_ptr()).to_string_lossy()
        )
    }
}
