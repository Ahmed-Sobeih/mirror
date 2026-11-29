use super::errors::Failure;

#[cfg(target_os = "linux")]
pub(super) struct Signals(mirror_node::signals::Signals);

#[cfg(target_os = "linux")]
impl Signals {
    pub(super) fn install() -> Result<Self, Failure> {
        mirror_node::signals::Signals::install()
            .map(Self)
            .map_err(|_| Failure::new("signal_setup"))
    }

    pub(super) fn requested(&self) -> bool {
        self.0.requested()
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) struct Signals;

#[cfg(not(target_os = "linux"))]
impl Signals {
    pub(super) fn install() -> Result<Self, Failure> {
        Err(Failure::new("unsupported_platform"))
    }

    pub(super) fn requested(&self) -> bool {
        false
    }
}
