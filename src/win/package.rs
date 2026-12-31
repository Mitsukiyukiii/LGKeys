//! The Store package cannot use the registry Run key: Windows keeps a packaged
//! app's HKCU writes private. It declares a startup task in the manifest instead.
use std::thread;
use windows::{
    core::{h, Result as WinResult, HSTRING},
    ApplicationModel::{
        Activation::ActivationKind, AppInstance, Package, StartupTask, StartupTaskState,
    },
};

// Must match TaskId in packaging/AppxManifest.xml.
fn task_id() -> &'static HSTRING {
    h!("LGKeysStartup")
}

pub(super) fn packaged() -> bool {
    Package::Current().is_ok()
}

// Waiting on WinRT would block window messages, so keep it off the UI thread.
fn off_ui<T: Send>(f: impl FnOnce() -> WinResult<T> + Send) -> Result<T, String> {
    thread::scope(|scope| scope.spawn(f).join())
        .map_err(|_| "Could not read sign-in settings.".to_string())?
        .map_err(|e| format!("Could not change sign-in settings ({}).", e.message()))
}

pub(super) fn startup_enabled() -> bool {
    off_ui(|| StartupTask::GetAsync(task_id())?.join()?.State()).is_ok_and(|state| {
        state == StartupTaskState::Enabled || state == StartupTaskState::EnabledByPolicy
    })
}

pub(super) fn toggle_startup() -> Result<(), String> {
    let (before, after) = off_ui(|| {
        let task = StartupTask::GetAsync(task_id())?.join()?;
        let before = task.State()?;
        if before == StartupTaskState::Enabled {
            task.Disable()?;
            return Ok((before, StartupTaskState::Disabled));
        }
        Ok((before, task.RequestEnableAsync()?.join()?))
    })?;
    if before == StartupTaskState::EnabledByPolicy || after == StartupTaskState::DisabledByPolicy {
        return Err("Sign-in startup is managed by a policy on this PC.".into());
    }
    // Windows does not let an app override a choice made in Settings.
    if after == StartupTaskState::DisabledByUser {
        return Err("Turn LGKeys on in Settings > Apps > Startup.".into());
    }
    Ok(())
}

pub(super) fn started_at_sign_in() -> bool {
    packaged()
        && AppInstance::GetActivatedEventArgs()
            .and_then(|args| args.Kind())
            .is_ok_and(|kind| kind == ActivationKind::StartupTask)
}
