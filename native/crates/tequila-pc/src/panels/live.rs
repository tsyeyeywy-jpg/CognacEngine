// Only choices that can be applied in this session. Keep the cap when resetting
// graphics, just as Reset All does. No controller, display or save settings.
pub(super) const LIVE_PERFORMANCE: &[(&str, &str)] = &[
    ("frame_rate", "48"),
    ("frame_generation", "off"),
    ("upscaler", "default"),
    ("upscaler_mode", "performance"),
    ("scaling_mode", "1/2"),
    ("draw_scale", "50%"),
    ("crowd_density", "40%"),
    ("traffic_density", "40%"),
    ("max_tex_upgrades_per_frame", "5"),
    ("directional_shadow_quality", "low"),
    ("local_shadow_quality", "low"),
    ("mirror_quality", "low"),
    ("water_lighting_quality", "low"),
    ("volumetrics_lighting_quality", "low"),
];

/// The expanded menu exposes this separately as a switch.
pub(super) const RR: (&str, &str) = ("ray_reconstruction", "off");

/// Only graphics. The cap, display, controls and startup-only settings stay put.
pub(super) fn resettable(key: &str, advanced: bool) -> bool {
    advanced || matches!(key,
        "upscaler" | "upscaler_mode" | "scaling_mode" | "frame_generation" | "frame_generator" | "reflex" |
        "upscaler_sharpening" | "frame_warp" | "frame_warp_reach" | "texture_detail" | "sharper_textures" |
        "taa" | "motion_blur" | "motion_blur_limit" | "motion_blur_scale" | "draw_scale" |
        "crowd_density" | "traffic_density" | "exposure" | "color_temperature" | "gamma" |
        "ray_reconstruction" | "rr_preset" | "upscaler_sharpener" | "dlss_preset" | "vignette" |
        "depth_of_field" | "heat_haze" | "lens_flare" | "screen_overlay" | "dark_edges" | "darkening_strength")
}
