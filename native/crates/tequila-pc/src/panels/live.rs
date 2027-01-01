// Only choices that can be applied in this session. Keep the cap when resetting
// graphics, just as Reset All does. No controller, display or save settings.
pub(super) const LIVE_PERFORMANCE: &[(&str, &str)] = &[
    // Keep the player's render resolution, upscaler, light and shadow choices.
    ("frame_rate", "48"),
    ("frame_generation", "off"),
    ("frame_warp", "off"),
    ("max_tex_upgrades_per_frame", "5"),
];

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
