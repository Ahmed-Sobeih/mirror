#[cfg(target_os = "linux")]
mod observation;
#[cfg(target_os = "linux")]
mod operator;
#[cfg(target_os = "linux")]
mod verification;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match operator::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mirror-v1: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("mirror-v1 requires Linux");
    std::process::ExitCode::FAILURE
}
