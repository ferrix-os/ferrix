//! First-process role selection and kernel object classification (BA.5).

use ferrix_kernel_boot_authority::Grants;
#[cfg(ferrix_personality = "user")]
pub(crate) use ferrix_kernel_boot_authority::{FURTHER, LINUXD};
pub(crate) use ferrix_kernel_boot_authority::{Held, Rows};

type Policy = Grants<{ crate::device::EXPLICIT_BIND }, { cfg!(ferrix_kernel_memory = "retyped") }>;
pub(crate) const DEVMGR: Rows = Policy::DEVMGR;
#[cfg(ferrix_personality = "user")]
pub(crate) const MANAGER: Rows = Policy::MANAGER;

/// Pass every object to the policy, including objects with no permitted row.
#[cfg(ferrix_personality = "user")]
pub(crate) trait Judge {
    fn judge<'a>(
        &self,
        given: impl Iterator<Item = (&'a crate::object::Object, ferrix_native_abi::rights::Rights)>,
    ) -> Result<(), &'static str>;
}

#[cfg(ferrix_personality = "user")]
impl Judge for Rows {
    fn judge<'a>(
        &self,
        given: impl Iterator<Item = (&'a crate::object::Object, ferrix_native_abi::rights::Rights)>,
    ) -> Result<(), &'static str> {
        use crate::object::Object;
        use ferrix_kernel_interfaces::{BootAuthority, BootObject};
        BootAuthority::judge(
            self,
            given.map(|(object, rights)| {
                let kind = match object {
                    Object::Job(job) if job.is_root() => BootObject::RootJob,
                    Object::Job(_) => BootObject::Job,
                    Object::DebugLog => BootObject::DebugLog,
                    Object::Channel(_) => BootObject::Channel,
                    Object::Device(_) => BootObject::Device,
                    Object::Vmo(_) => BootObject::Vmo,
                    Object::Console => BootObject::Console,
                    Object::Region(_) => BootObject::Region,
                    _ => BootObject::Unsupported,
                };
                (kind, rights.0)
            }),
        )
    }
}
