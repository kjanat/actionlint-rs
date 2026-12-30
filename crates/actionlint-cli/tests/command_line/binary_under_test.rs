use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

fn user_cache_home_of_the_running_test() -> PathBuf {
    let test_name = std::thread::current()
        .name()
        .unwrap_or("main")
        .replace("::", "-");
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("user-cache-homes")
        .join(test_name)
}

pub fn actionlint_command() -> Command {
    let cache_home = user_cache_home_of_the_running_test();
    let mut command = Command::new(env!("CARGO_BIN_EXE_actionlint"));
    command
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env("HOME", &cache_home)
        .env("XDG_CACHE_HOME", cache_home.join(".cache"));
    command
}
