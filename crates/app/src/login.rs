//! Launch on login via ServiceManagement on macOS 13 and newer.

use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn status() -> SMAppServiceStatus {
    // SAFETY: mainAppService is available on the bundle's minimum macOS version.
    unsafe { SMAppService::mainAppService().status() }
}

/// A registration awaiting approval can still be removed by the user.
pub fn is_enabled(status: SMAppServiceStatus) -> bool {
    matches!(
        status,
        SMAppServiceStatus::Enabled | SMAppServiceStatus::RequiresApproval
    )
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if is_enabled(status()) == enabled {
        return Ok(());
    }

    // SAFETY: These synchronous methods operate on this app's main service.
    // The bindings handle the NSError out parameter and retain the error.
    let result = unsafe {
        let service = SMAppService::mainAppService();
        if enabled {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    result.map_err(|error| error.localizedDescription().to_string())
}
