use std::{
    ffi::c_void,
    fs,
    io::ErrorKind,
    mem::{size_of, transmute},
    path::Path,
    ptr::null_mut,
};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{s, w},
};

use crate::storage::replace_file;

const FRL_FPS: u32 = 0x10835002;
const FRL_FPS_BACKGROUND: u32 = 0x10835005;
const SETTING_NOT_FOUND: i32 = -160;
const EXECUTABLE_NOT_FOUND: i32 = -166;
const AMBIGUOUS_EXECUTABLE: i32 = -182;
const PROFILE_NAME: &str = "RbxDeck Roblox Player";
const PLAYER_EXE: &str = "RobloxPlayerBeta.exe";
const UNICODE_SIZE: usize = 2048;
const BINARY_WORDS: usize = 1025;
type Handle = *mut c_void;
type Proc = unsafe extern "C" fn();
type Query = unsafe extern "C" fn(u32) -> Option<Proc>;
type Basic = unsafe extern "C" fn() -> i32;
type Create = unsafe extern "C" fn(*mut Handle) -> i32;
type SessionCall = unsafe extern "C" fn(Handle) -> i32;
type FindApp = unsafe extern "C" fn(Handle, *const u16, *mut Handle, *mut Application) -> i32;
type ProfileCall = unsafe extern "C" fn(Handle, Handle, *mut ProfileInfo) -> i32;
type CreateProfile = unsafe extern "C" fn(Handle, *mut ProfileInfo, *mut Handle) -> i32;
type CreateApp = unsafe extern "C" fn(Handle, Handle, *mut Application) -> i32;
type DeleteProfile = unsafe extern "C" fn(Handle, Handle) -> i32;
type GetSetting = unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32;
type SetSetting = unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32;
type DeleteSetting = unsafe extern "C" fn(Handle, Handle, u32) -> i32;

// NVIDIA's published NVDRS V1 layouts. Each binary union starts with a DWORD
// length and has capacity for 4096 bytes, giving the union four-byte alignment.
#[repr(C)]
struct Application {
    version: u32,
    predefined: u32,
    app_name: [u16; UNICODE_SIZE],
    friendly_name: [u16; UNICODE_SIZE],
    launcher: [u16; UNICODE_SIZE],
}
#[repr(C)]
struct ProfileInfo {
    version: u32,
    name: [u16; UNICODE_SIZE],
    gpu_support: u32,
    predefined: u32,
    apps: u32,
    settings: u32,
}
#[repr(C)]
struct Setting {
    version: u32,
    name: [u16; UNICODE_SIZE],
    id: u32,
    kind: u32,
    location: u32,
    current_predefined: u32,
    predefined_valid: u32,
    predefined: [u32; BINARY_WORDS],
    current: [u32; BINARY_WORDS],
}

const fn version<T>() -> u32 {
    (1 << 16) | size_of::<T>() as u32
}

#[derive(Clone, Copy, Debug)]
enum NvError {
    Driver,
    Missing,
    Profile,
    Write,
}

struct Module(HMODULE, Option<Basic>);
impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: The handle was obtained from LoadLibraryExW and is released once.
        unsafe {
            if let Some(unload) = self.1 {
                unload();
            }
            let _ = FreeLibrary(self.0);
        }
    }
}

struct Api {
    _module: Module,
    create: Create,
    destroy: SessionCall,
    load: SessionCall,
    save: SessionCall,
    find: FindApp,
    base: CreateProfileLookup,
    global: CreateProfileLookup,
    profile: ProfileCall,
    create_profile: CreateProfile,
    create_app: CreateApp,
    delete_profile: DeleteProfile,
    get: GetSetting,
    set: SetSetting,
    delete: DeleteSetting,
}
type CreateProfileLookup = unsafe extern "C" fn(Handle, *mut Handle) -> i32;

impl Api {
    fn open() -> Result<Self, NvError> {
        // SAFETY: Search is restricted to the operating system directory.
        let mut module = Module(
            unsafe { LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
                .map_err(|_| NvError::Driver)?,
            None,
        );
        // SAFETY: This published NVAPI export accepts a 32-bit interface ID.
        let query: Query = unsafe {
            transmute(GetProcAddress(module.0, s!("nvapi_QueryInterface")).ok_or(NvError::Driver)?)
        };
        macro_rules! load {
            ($id:expr, $signature:ty) => {{
                // SAFETY: Each ID and matching C signature come from the NVIDIA NVAPI headers.
                unsafe { transmute::<Proc, $signature>(query($id).ok_or(NvError::Driver)?) }
            }};
        }
        let init = load!(0x0150e828, Basic);
        let unload = load!(0xd22bdd7e, Basic);
        // SAFETY: The library is loaded and the published init function has no arguments.
        if unsafe { init() } != 0 {
            return Err(NvError::Driver);
        }
        module.1 = Some(unload);
        Ok(Self {
            _module: module,
            create: load!(0x0694d52e, Create),
            destroy: load!(0xdad9cff8, SessionCall),
            load: load!(0x375dbd6b, SessionCall),
            save: load!(0xfcbc7e14, SessionCall),
            find: load!(0xeee566b2, FindApp),
            base: load!(0xda8466a0, CreateProfileLookup),
            global: load!(0x617bff9f, CreateProfileLookup),
            profile: load!(0x61cd6fd6, ProfileCall),
            create_profile: load!(0xcc176068, CreateProfile),
            create_app: load!(0x4347a9de, CreateApp),
            delete_profile: load!(0x17093206, DeleteProfile),
            get: load!(0x73bf8338, GetSetting),
            set: load!(0x577dd202, SetSetting),
            delete: load!(0xe4a26362, DeleteSetting),
        })
    }

    fn session(&self) -> Result<Session<'_>, NvError> {
        let mut handle = null_mut();
        // SAFETY: The create call receives writable handle storage.
        if unsafe { (self.create)(&mut handle) } != 0 || handle.is_null() {
            return Err(NvError::Driver);
        }
        let session = Session { api: self, handle };
        // SAFETY: The session is valid and remains owned by its guard.
        if unsafe { (self.load)(handle) } != 0 {
            return Err(NvError::Driver);
        }
        Ok(session)
    }
}

struct Session<'a> {
    api: &'a Api,
    handle: Handle,
}

struct Profile {
    handle: Handle,
    name: String,
    settings: u32,
    predefined: bool,
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        // SAFETY: This guard uniquely owns a driver session in the live library.
        unsafe { (self.api.destroy)(self.handle) };
    }
}

impl Session<'_> {
    fn roblox_profile(&self) -> Result<Profile, NvError> {
        // SAFETY: The V1 records are C-compatible integer and UTF-16 buffers, which admit zero.
        let (mut application, mut info): (Application, ProfileInfo) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        application.version = version::<Application>();
        info.version = version::<ProfileInfo>();
        let (mut profile, mut base, mut global) = (null_mut(), null_mut(), null_mut());
        // SAFETY: The application output record and handle storage are valid.
        let found = unsafe {
            (self.api.find)(
                self.handle,
                w!("RobloxPlayerBeta.exe").as_ptr(),
                &mut profile,
                &mut application,
            )
        };
        if found == EXECUTABLE_NOT_FOUND {
            return Err(NvError::Missing);
        }
        if found == AMBIGUOUS_EXECUTABLE {
            return Err(NvError::Profile);
        }
        if found != 0 || profile.is_null() {
            return Err(NvError::Driver);
        }
        // SAFETY: All output records and handles are live and have the declared V1 versions.
        let read = unsafe {
            (self.api.base)(self.handle, &mut base) == 0
                && (self.api.global)(self.handle, &mut global) == 0
                && (self.api.profile)(self.handle, profile, &mut info) == 0
        };
        if !read {
            return Err(NvError::Driver);
        }
        let executable = read_name(&application.app_name);
        if profile == base
            || profile == global
            || !Path::new(&executable)
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(PLAYER_EXE))
        {
            return Err(NvError::Profile);
        }
        Ok(Profile {
            handle: profile,
            name: read_name(&info.name),
            settings: info.settings,
            predefined: info.predefined != 0,
        })
    }

    fn create_roblox_profile(&self) -> Result<Profile, NvError> {
        // SAFETY: All fields are C-compatible integers or UTF-16 buffers.
        let (mut application, mut profile): (Application, ProfileInfo) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        application.version = version::<Application>();
        profile.version = version::<ProfileInfo>();
        write_name(&mut application.app_name, PLAYER_EXE);
        write_name(&mut application.friendly_name, "Roblox Player");
        write_name(&mut profile.name, PROFILE_NAME);
        let mut handle = null_mut();
        // SAFETY: The initialized V1 records and output handle remain live during both calls.
        if unsafe { (self.api.create_profile)(self.handle, &mut profile, &mut handle) } != 0
            || handle.is_null()
            // SAFETY: The new profile and its single application are in this same unsaved session.
            || unsafe { (self.api.create_app)(self.handle, handle, &mut application) } != 0
        {
            return Err(NvError::Profile);
        }
        Ok(Profile {
            handle,
            name: PROFILE_NAME.into(),
            settings: 0,
            predefined: false,
        })
    }

    fn remove_profile(&self, profile: Handle) -> Result<(), NvError> {
        // SAFETY: The caller verifies that RbxDeck created this profile and it has no unrelated settings.
        if unsafe { (self.api.delete_profile)(self.handle, profile) } != 0
            // SAFETY: This session and its staged deletion are live.
            || unsafe { (self.api.save)(self.handle) } != 0
        {
            return Err(NvError::Write);
        }
        Ok(())
    }

    fn local_value(&self, profile: Handle, setting_id: u32) -> Result<Option<u32>, NvError> {
        // SAFETY: The structure consists of zero-valid C integer fields and buffers.
        let mut setting: Setting = unsafe { std::mem::zeroed() };
        setting.version = version::<Setting>();
        // SAFETY: The profile belongs to this session, and the writable V1 buffer lives through the call.
        match unsafe { (self.api.get)(self.handle, profile, setting_id, &mut setting) } {
            SETTING_NOT_FOUND => Ok(None),
            0 if setting.kind == 0 => Ok((setting.location == 0
                && setting.current_predefined == 0)
                .then_some(setting.current[0])),
            _ => Err(NvError::Write),
        }
    }

    fn write(&self, profile: Handle, setting_id: u32, value: Option<u32>) -> Result<(), NvError> {
        let result = if let Some(value) = value {
            // SAFETY: The structure consists of C integer fields and buffers.
            let mut setting: Setting = unsafe { std::mem::zeroed() };
            setting.version = version::<Setting>();
            setting.id = setting_id;
            setting.current[0] = value;
            // SAFETY: The V1 structure is live; kind zero specifies a DWORD in current[0].
            unsafe { (self.api.set)(self.handle, profile, &mut setting) }
        } else {
            // SAFETY: Deletes only the user override for this setting in the verified profile.
            unsafe { (self.api.delete)(self.handle, profile, setting_id) }
        };
        // SAFETY: Saves dirty settings only for this previously loaded DRS session.
        if result != 0 || unsafe { (self.api.save)(self.handle) } != 0 {
            return Err(NvError::Write);
        }
        Ok(())
    }
}

fn read_name(data: &[u16]) -> String {
    let end = data
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(data.len());
    String::from_utf16_lossy(&data[..end])
}

fn write_name(data: &mut [u16], name: &str) {
    for (slot, unit) in data.iter_mut().zip(name.encode_utf16()) {
        *slot = unit;
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Backup {
    profile: String,
    previous: Option<u32>,
    applied: Option<u32>,
    previous_bg: Option<u32>,
    applied_bg: Option<u32>,
    created: bool,
}

pub(crate) fn apply(
    journal: &Path,
    fps: Option<u32>,
    background_fps: Option<u32>,
) -> (bool, bool, &'static str) {
    if fps.is_none() && background_fps.is_none() {
        return (false, false, "Off");
    }
    let result = (|| -> Result<(bool, bool, &'static str), NvError> {
        let api = Api::open()?;
        let session = api.session()?;
        let (profile, created) = match session.roblox_profile() {
            Ok(profile) => (profile, false),
            Err(NvError::Missing) => (session.create_roblox_profile()?, true),
            Err(error) => return Err(error),
        };
        let previous = session.local_value(profile.handle, FRL_FPS)?;
        let previous_bg = session
            .local_value(profile.handle, FRL_FPS_BACKGROUND)
            .ok()
            .flatten();
        if previous == fps && previous_bg == background_fps {
            return Ok((
                fps.is_some(),
                background_fps.is_some(),
                "Saved to Roblox NVIDIA profile (applies to newly launched windows).",
            ));
        }
        if journal.try_exists().map_err(|_| NvError::Write)? {
            return Err(NvError::Write);
        }
        let mut fg_ok = false;
        if let Some(cap) = fps {
            session.write(profile.handle, FRL_FPS, Some(cap))?;
            fg_ok = true;
        }
        let mut bg_ok = false;
        if let Some(bg_cap) = background_fps
            && session
                .write(profile.handle, FRL_FPS_BACKGROUND, Some(bg_cap))
                .is_ok()
        {
            bg_ok = true;
        }
        let check = api.session()?;
        let checked_profile = check.roblox_profile()?;
        if checked_profile.name != profile.name {
            return Err(NvError::Write);
        }
        if fg_ok && check.local_value(checked_profile.handle, FRL_FPS)? != fps {
            return Err(NvError::Write);
        }
        if bg_ok
            && check
                .local_value(checked_profile.handle, FRL_FPS_BACKGROUND)
                .ok()
                .flatten()
                != background_fps
        {
            bg_ok = false;
        }
        if !fg_ok && !bg_ok {
            return Err(NvError::Write);
        }
        let backup = Backup {
            profile: profile.name,
            previous,
            applied: fg_ok.then_some(fps).flatten(),
            previous_bg,
            applied_bg: bg_ok.then_some(background_fps).flatten(),
            created,
        };
        let bytes = serde_json::to_vec(&backup).map_err(|_| NvError::Write)?;
        replace_file(journal, &bytes).map_err(|_| NvError::Write)?;
        let note = if background_fps.is_some() && !bg_ok {
            "Foreground FPS saved; driver blocked Background FPS (set it in NVIDIA Control Panel)."
        } else {
            "Saved to Roblox NVIDIA profile (applies to newly launched windows)."
        };
        Ok((fg_ok, bg_ok, note))
    })();
    match result {
        Ok(outcome) => outcome,
        Err(NvError::Driver) => (false, false, "NVIDIA Driver Settings unavailable."),
        Err(NvError::Missing | NvError::Profile) => {
            (false, false, "Roblox NVIDIA profile unavailable.")
        }
        Err(NvError::Write) => (false, false, "NVIDIA profile cap could not be confirmed."),
    }
}

pub(crate) fn restore(journal: &Path) -> bool {
    let backup: Backup = match fs::read(journal) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(backup) => backup,
            Err(_) => return false,
        },
        Err(error) => return error.kind() == ErrorKind::NotFound,
    };
    (|| {
        let api = Api::open().ok()?;
        let session = api.session().ok()?;
        let profile = match session.roblox_profile() {
            Ok(profile) => profile,
            Err(NvError::Missing) if backup.created => return fs::remove_file(journal).ok(),
            Err(_) => return None,
        };
        if profile.name != backup.profile {
            return None;
        }
        let current = session.local_value(profile.handle, FRL_FPS).ok()?;
        let current_bg = session
            .local_value(profile.handle, FRL_FPS_BACKGROUND)
            .ok()?;
        let managed_fg = backup.applied.is_some() && current == backup.applied;
        let managed_bg = backup.applied_bg.is_some() && current_bg == backup.applied_bg;
        let expected_settings = usize::from(managed_fg) + usize::from(managed_bg);
        if backup.created
            && profile.name == PROFILE_NAME
            && !profile.predefined
            && profile.settings as usize <= expected_settings
        {
            session.remove_profile(profile.handle).ok()?;
        } else {
            if managed_fg {
                session.write(profile.handle, FRL_FPS, backup.previous).ok()?;
            }
            if managed_bg {
                session
                    .write(profile.handle, FRL_FPS_BACKGROUND, backup.previous_bg)
                    .ok()?;
            }
        }
        fs::remove_file(journal).ok()
    })()
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drs_v1_abi_sizes_match_the_nvidia_headers() {
        assert_eq!(size_of::<Application>(), 12_296);
        assert_eq!(size_of::<ProfileInfo>(), 4_116);
        assert_eq!(size_of::<Setting>(), 12_320);
    }

    #[test]
    #[ignore = "requires an installed NVIDIA driver and reads DRS without making changes"]
    fn opens_nvidia_drs_read_only() {
        let api = Api::open().unwrap();
        let session = api.session().unwrap();
        match session.roblox_profile() {
            Ok(profile) => {
                session.local_value(profile.handle, FRL_FPS).unwrap();
            }
            Err(NvError::Missing | NvError::Profile) => {}
            Err(error) => panic!("Could not read the Roblox NVIDIA profile: {error:?}"),
        }
    }
}
