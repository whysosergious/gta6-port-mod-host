//! Builds MinHook, and exports what Windows' own xinput1_4.dll does, at its
//! ordinals.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=minhook");
    cc::Build::new()
        .files(["hook.c", "buffer.c", "trampoline.c", "hde/hde64.c"].map(|f| format!("minhook/src/{f}")))
        .warnings(false)
        .compile("minhook");
    for e in [
        "XInputGetState=host_get_state,@2",
        "XInputSetState=host_set_state,@3",
        "XInputGetCapabilities=host_get_capabilities,@4",
        "XInputEnable=host_enable,@5",
        "XInputGetBatteryInformation=host_battery,@7",
        "XInputGetKeystroke=host_keystroke,@8",
        "XInputGetAudioDeviceIds=host_audio_ids,@10",
        "xinput_100=host_100,@100,NONAME",
        "xinput_101=host_101,@101,NONAME",
        "xinput_102=host_102,@102,NONAME",
        "xinput_103=host_103,@103,NONAME",
        "xinput_104=host_104,@104,NONAME",
        "xinput_108=host_108,@108,NONAME",
    ] {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{e}");
    }
}
