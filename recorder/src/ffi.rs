//! The part of libobs 33 the recorder uses. Layouts follow obs.h, obs-output.h and obs-encoder.h
//! of 33.0.3: check them again when the bundled OBS version changes.
#![allow(non_camel_case_types)]
use std::ffi::{c_char, c_int, c_longlong, c_void};

macro_rules! opaque { ($($n:ident),*) => { $(#[repr(C)] pub struct $n { _p: [u8; 0] })* } }
opaque!(
    obs_module, obs_source, obs_scene, obs_sceneitem, obs_data, obs_encoder, obs_output, obs_properties,
    obs_property, obs_volmeter, video_output, audio_output, gs_texrender, gs_texture, gs_stagesurf
);

#[repr(C)]
pub struct obs_video_info {
    pub graphics_module: *const c_char,
    pub fps_num: u32,
    pub fps_den: u32,
    pub base_width: u32,
    pub base_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub output_format: c_int,
    pub adapter: u32,
    pub gpu_conversion: bool,
    pub colorspace: c_int,
    pub range: c_int,
    pub scale_type: c_int,
}

#[repr(C)]
pub struct obs_audio_info2 {
    pub samples_per_sec: u32,
    pub speakers: c_int,
    pub max_buffering_ms: u32,
    pub fixed_buffering: bool,
}

#[repr(C)]
pub struct encoder_packet {
    pub data: *mut u8,
    pub size: usize,
    pub pts: i64,
    pub dts: i64,
    pub timebase_num: i32,
    pub timebase_den: i32,
    pub kind: c_int,
    pub keyframe: bool,
    pub dts_usec: i64,
    pub sys_dts_usec: i64,
    pub priority: c_int,
    pub drop_priority: c_int,
    pub track_idx: usize,
    pub encoder: *mut obs_encoder,
}

#[repr(C)]
pub struct obs_output_info {
    pub id: *const c_char,
    pub flags: u32,
    pub get_name: Option<extern "C" fn(*mut c_void) -> *const c_char>,
    pub create: Option<extern "C" fn(*mut obs_data, *mut obs_output) -> *mut c_void>,
    pub destroy: Option<extern "C" fn(*mut c_void)>,
    pub start: Option<extern "C" fn(*mut c_void) -> bool>,
    pub stop: Option<extern "C" fn(*mut c_void, u64)>,
    pub raw_video: *const c_void,
    pub raw_audio: *const c_void,
    pub encoded_packet: Option<extern "C" fn(*mut c_void, *mut encoder_packet)>,
    pub update: *const c_void,
    pub get_defaults: *const c_void,
    pub get_properties: *const c_void,
    pub unused1: *const c_void,
    pub get_total_bytes: *const c_void,
    pub get_dropped_frames: *const c_void,
    pub type_data: *const c_void,
    pub free_type_data: *const c_void,
    pub get_congestion: *const c_void,
    pub get_connect_time_ms: *const c_void,
    pub encoded_video_codecs: *const c_char,
    pub encoded_audio_codecs: *const c_char,
    pub raw_audio2: *const c_void,
    pub protocols: *const c_char,
}

#[repr(C)]
pub struct vec2 {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
pub struct dstr {
    pub array: *mut c_char,
    pub len: usize,
    pub capacity: usize,
}

pub const OUTPUT_FLAGS: u32 = 1 | 2 | 4 | 16; // AV, encoded, several audio tracks
pub const GS_BGRA: c_int = 5;
pub const OBS_ORDER_MOVE_TOP: c_int = 2;
pub const OBS_ORDER_MOVE_BOTTOM: c_int = 3;

pub type LogHandler = extern "C" fn(c_int, *const c_char, *mut c_void, *mut c_void);
pub type CrashHandler = extern "C" fn(*const c_char, *mut c_void, *mut c_void);
pub type MeterCallback = extern "C" fn(*mut c_void, *const f32, *const f32, *const f32);

#[link(name = "obs", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn obs_startup(locale: *const c_char, config: *const c_char, store: *mut c_void) -> bool;
    pub fn obs_reset_video(ovi: *mut obs_video_info) -> c_int;
    pub fn obs_reset_audio2(oai: *const obs_audio_info2) -> bool;
    pub fn obs_open_module(m: *mut *mut obs_module, path: *const c_char, data: *const c_char) -> c_int;
    pub fn obs_init_module(m: *mut obs_module) -> bool;
    pub fn obs_post_load_modules();
    pub fn obs_get_video() -> *mut video_output;
    pub fn obs_get_audio() -> *mut audio_output;
    pub fn obs_get_active_fps() -> f64;
    pub fn obs_get_lagged_frames() -> u32;
    pub fn obs_get_total_frames() -> u32;
    pub fn base_set_log_handler(h: LogHandler, param: *mut c_void);
    pub fn base_set_crash_handler(h: CrashHandler, param: *mut c_void);
    pub fn dstr_vprintf(d: *mut dstr, format: *const c_char, args: *mut c_void);
    pub fn bfree(p: *mut c_void);
    pub fn os_gettime_ns() -> u64;

    pub fn obs_data_create() -> *mut obs_data;
    pub fn obs_data_release(d: *mut obs_data);
    pub fn obs_data_set_string(d: *mut obs_data, n: *const c_char, v: *const c_char);
    pub fn obs_data_set_int(d: *mut obs_data, n: *const c_char, v: c_longlong);
    pub fn obs_data_set_bool(d: *mut obs_data, n: *const c_char, v: bool);

    pub fn obs_source_create(id: *const c_char, name: *const c_char, s: *mut obs_data, hk: *mut obs_data) -> *mut obs_source;
    pub fn obs_source_release(s: *mut obs_source);
    pub fn obs_source_get_width(s: *mut obs_source) -> u32;
    pub fn obs_source_update(s: *mut obs_source, settings: *mut obs_data);
    pub fn obs_source_get_height(s: *mut obs_source) -> u32;
    pub fn obs_source_set_audio_mixers(s: *mut obs_source, mixers: u32);
    pub fn obs_source_set_muted(s: *mut obs_source, muted: bool);
    pub fn obs_source_video_render(s: *mut obs_source);
    pub fn obs_get_output_source(channel: u32) -> *mut obs_source;
    pub fn obs_set_output_source(channel: u32, s: *mut obs_source);
    pub fn obs_scene_create(name: *const c_char) -> *mut obs_scene;
    pub fn obs_scene_get_source(s: *const obs_scene) -> *mut obs_source;
    pub fn obs_scene_add(s: *mut obs_scene, src: *mut obs_source) -> *mut obs_sceneitem;
    pub fn obs_sceneitem_remove(i: *mut obs_sceneitem);
    pub fn obs_sceneitem_set_visible(i: *mut obs_sceneitem, v: bool) -> bool;
    pub fn obs_sceneitem_set_order(i: *mut obs_sceneitem, movement: c_int);
    pub fn obs_sceneitem_set_bounds_type(i: *mut obs_sceneitem, t: c_int);
    pub fn obs_sceneitem_set_bounds(i: *mut obs_sceneitem, b: *const vec2);

    pub fn obs_get_source_properties(id: *const c_char) -> *mut obs_properties;
    pub fn obs_properties_destroy(p: *mut obs_properties);
    pub fn obs_properties_get(p: *mut obs_properties, n: *const c_char) -> *mut obs_property;
    pub fn obs_property_list_item_count(p: *mut obs_property) -> usize;
    pub fn obs_property_list_item_name(p: *mut obs_property, i: usize) -> *const c_char;
    pub fn obs_property_list_item_string(p: *mut obs_property, i: usize) -> *const c_char;

    pub fn obs_enum_encoder_types(i: usize, id: *mut *const c_char) -> bool;
    pub fn obs_video_encoder_create(id: *const c_char, name: *const c_char, s: *mut obs_data, hk: *mut obs_data) -> *mut obs_encoder;
    pub fn obs_audio_encoder_create(id: *const c_char, name: *const c_char, s: *mut obs_data, mixer: usize, hk: *mut obs_data) -> *mut obs_encoder;
    pub fn obs_encoder_release(e: *mut obs_encoder);
    pub fn obs_encoder_set_video(e: *mut obs_encoder, v: *mut video_output);
    pub fn obs_encoder_set_audio(e: *mut obs_encoder, a: *mut audio_output);
    pub fn obs_encoder_get_extra_data(e: *const obs_encoder, data: *mut *mut u8, size: *mut usize) -> bool;
    pub fn obs_encoder_get_codec(e: *const obs_encoder) -> *const c_char;
    pub fn obs_encoder_get_frame_size(e: *const obs_encoder) -> usize;
    pub fn obs_encoder_get_priming_samples(e: *const obs_encoder) -> u32;

    pub fn obs_register_output_s(info: *const obs_output_info, size: usize);
    pub fn obs_output_create(id: *const c_char, name: *const c_char, s: *mut obs_data, hk: *mut obs_data) -> *mut obs_output;
    pub fn obs_output_release(o: *mut obs_output);
    pub fn obs_output_start(o: *mut obs_output) -> bool;
    pub fn obs_output_stop(o: *mut obs_output);
    pub fn obs_output_active(o: *const obs_output) -> bool;
    pub fn obs_output_set_video_encoder(o: *mut obs_output, e: *mut obs_encoder);
    pub fn obs_output_set_audio_encoder(o: *mut obs_output, e: *mut obs_encoder, i: usize);
    pub fn obs_output_get_last_error(o: *mut obs_output) -> *const c_char;
    pub fn obs_output_can_begin_data_capture(o: *const obs_output, flags: u32) -> bool;
    pub fn obs_output_initialize_encoders(o: *mut obs_output, flags: u32) -> bool;
    pub fn obs_output_begin_data_capture(o: *mut obs_output, flags: u32) -> bool;
    pub fn obs_output_end_data_capture(o: *mut obs_output);

    pub fn obs_volmeter_create(kind: c_int) -> *mut obs_volmeter;
    pub fn obs_volmeter_attach_source(m: *mut obs_volmeter, s: *mut obs_source) -> bool;
    pub fn obs_volmeter_add_callback(m: *mut obs_volmeter, cb: MeterCallback, param: *mut c_void);

    pub fn obs_enter_graphics();
    pub fn obs_leave_graphics();
    pub fn gs_texrender_create(format: c_int, zs: c_int) -> *mut gs_texrender;
    pub fn gs_texrender_reset(t: *mut gs_texrender);
    pub fn gs_texrender_begin(t: *mut gs_texrender, cx: u32, cy: u32) -> bool;
    pub fn gs_clear(flags: u32, color: *const vec4, depth: f32, stencil: u8);
    pub fn gs_texrender_end(t: *mut gs_texrender);
    pub fn gs_texrender_get_texture(t: *const gs_texrender) -> *mut gs_texture;
    pub fn gs_ortho(l: f32, r: f32, t: f32, b: f32, n: f32, f: f32);
    pub fn gs_stagesurface_create(w: u32, h: u32, format: c_int) -> *mut gs_stagesurf;
    pub fn gs_stage_texture(dst: *mut gs_stagesurf, src: *mut gs_texture);
    pub fn gs_stagesurface_map(s: *mut gs_stagesurf, data: *mut *mut u8, linesize: *mut u32) -> bool;
    pub fn gs_stagesurface_unmap(s: *mut gs_stagesurf);
}

#[repr(C, align(16))]
pub struct vec4(pub [f32; 4]);
pub const GS_CLEAR_COLOR: u32 = 1;
