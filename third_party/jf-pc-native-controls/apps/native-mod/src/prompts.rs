//! The on-screen button pictures: key caps of the bound keys while the keyboard and mouse are in
//! use; while a controller is, the title's Xbox buttons or PlayStation symbols (issue #10).

use larp_game::prompts::{Style, hook};
use larp_hle::modules::gameinput::mnk::{self, PromptMode};
use larp_hle::modules::gameinput::{LastInput, last_input, playstation};
use larp_loader::LoadedImage;

/// # Safety
/// `image` is the mapped title of the build `hash`, and no title code runs yet.
pub unsafe fn install(image: &LoadedImage, hash: &str) {
    let Some(build) = larp_game::identify(hash) else { return };
    let Some(keys) = crate::native_input::prompt_keys() else { return };
    larp_game::prompts::add_icons_for_every_key();
    larp_game::prompts::use_bound_keys(keys);
    if let Some(down) = crate::native_input::list_down_key() {
        larp_game::prompts::use_paired_down(down);
    }
    let own = mnk::prompt_mode();
    // `LARP_PROMPTS = xbox` only turns the launcher's own prompts off, as our README asks of LARP users: from the
    // environment only PlayStation counts, Xbox only from the launcher's `bindings.ini`.
    let launcher = crate::setup::launcher_prompts()
        .and_then(PromptMode::parse_env)
        .filter(|&mode| mode == PromptMode::PlayStation)
        .or_else(mnk::launcher_prompt_mode);
    let plugged_in = own == PromptMode::Auto && launcher_pad(launcher).is_none() && playstation::plugged_in();
    let pad = pad_style(own, launcher, plugged_in);
    tracing::info!(
        ?own,
        ?launcher,
        plugged_in,
        "prompts: controller icons {}",
        match (own, pad) {
            (PromptMode::Keys, _) => "are key caps too (Button prompts = keys)",
            (_, Some(_)) => "are PlayStation symbols",
            (_, None) => "are the title's Xbox buttons",
        }
    );
    let keys_only = own == PromptMode::Keys;
    let pick: hook::Pick = Box::new(move || match last_input() {
        _ if keys_only => Some(Style::KeyCaps),
        Some(LastInput::PlayStationPad) if own == PromptMode::Auto => Some(Style::PlayStation),
        Some(LastInput::Pad | LastInput::PlayStationPad) => pad,
        _ => Some(Style::KeyCaps),
    });
    // SAFETY: the caller's promise.
    match unsafe { hook::install(image, build.key_prompts, vec![Style::KeyCaps, Style::PlayStation], pick) } {
        Ok(()) => tracing::info!("prompts: hook placed"),
        Err(refused) => tracing::warn!("prompts: {refused}"),
    }
}

/// The controller's look the launcher was set to (`Some(None)`: Xbox); `None` for no choice or `auto`.
fn launcher_pad(launcher: Option<PromptMode>) -> Option<Option<Style>> {
    match launcher? {
        PromptMode::PlayStation => Some(Some(Style::PlayStation)),
        PromptMode::Xbox => Some(None),
        PromptMode::Auto | PromptMode::Keys => None,
    }
}

/// What a controller's prompts show (`None`: the title's own Xbox buttons): our `Prompts` line in
/// the F2 menu first, then the launcher's choice in `auto`, then a PlayStation pad plugged in.
fn pad_style(own: PromptMode, launcher: Option<PromptMode>, plugged_in: bool) -> Option<Style> {
    match own {
        PromptMode::PlayStation => Some(Style::PlayStation),
        PromptMode::Xbox => None,
        PromptMode::Auto | PromptMode::Keys => {
            launcher_pad(launcher).unwrap_or_else(|| plugged_in.then_some(Style::PlayStation))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controllers_look() {
        use PromptMode::*;
        const PS: Option<Style> = Some(Style::PlayStation);
        // Ours first.
        assert_eq!(pad_style(PlayStation, Some(Xbox), false), PS);
        assert_eq!(pad_style(Xbox, Some(PlayStation), true), None);
        // Then the launcher's (issue #10: VODKA's "Button icons" on PlayStation).
        assert_eq!(pad_style(Auto, Some(PlayStation), false), PS);
        assert_eq!(pad_style(Auto, Some(Xbox), true), None);
        // Then the pad plugged in.
        assert_eq!(pad_style(Auto, Some(Auto), true), PS);
        assert_eq!(pad_style(Auto, None, true), PS);
        assert_eq!(pad_style(Auto, None, false), None);
    }
}
