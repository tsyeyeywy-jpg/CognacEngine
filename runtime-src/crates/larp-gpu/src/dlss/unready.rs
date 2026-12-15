//! Why DLSS could not be readied ([`super::prepare`]): in full for the log
//! and the menu, and in the few words the F9 overlay's row has room for.

use std::path::{Path, PathBuf};

/// DLSS's library, which the player puts there (NVIDIA's, not ours).
const LIBRARY: &str = "nvngx_dlss.dll";

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unready {
    pub(super) short: String,
    pub(super) why: String,
}

impl Unready {
    fn new(short: impl Into<String>, why: impl Into<String>) -> Unready {
        Unready { short: short.into(), why: why.into() }
    }

    pub(super) fn no_device() -> Unready {
        Unready::new("no host D3D12 device", "no host D3D12 device")
    }

    /// The driver's library was not found: `why` names where.
    pub(super) fn no_core(why: String) -> Unready {
        Unready::new("no NGX core in the driver", why)
    }

    /// It has no function of a name.
    pub(super) fn other_core(why: String) -> Unready {
        Unready::new("NGX core of another kind", why)
    }

    /// NGX answered `result` to its initialisation.
    pub(super) fn init_refused(result: u32, core: &str) -> Unready {
        Unready::new(
            format!("NGX init refused: {result:#x}"),
            format!("NGX init refused ({}; core {core})", super::result_text(result)),
        )
    }

    pub(super) fn unknown_layout() -> Unready {
        Unready::new("NGX maps of another layout", "NGX's parameter maps have neither known layout")
    }

    /// It answered `result` to the question what it can do.
    pub(super) fn no_capabilities(result: u32) -> Unready {
        Unready::new(
            format!("NGX says nothing: {result:#x}"),
            format!("NGX gave no capability parameters ({})", super::result_text(result)),
        )
    }

    pub(super) fn old_driver() -> Unready {
        Unready::new("DLSS needs a newer driver", "DLSS needs a newer driver")
    }

    /// NGX says that DLSS cannot run (`SuperSampling.Available` and
    /// `.FeatureInitResult` as it has them); `places` are where it looks for
    /// the library, each with whether the file is there.
    pub(super) fn unavailable(available: Option<i32>, init_result: Option<i32>, places: &[(PathBuf, bool)]) -> Unready {
        let available = available.map_or("not given".to_owned(), |a| a.to_string());
        let said = format!("SuperSampling.Available {available}, FeatureInitResult {}", super::init_result_text(init_result));
        match places.iter().find(|(_, there)| *there) {
            // It has none to load: that is the reason, whatever it says.
            None if !places.is_empty() => {
                let places: Vec<String> = places.iter().map(|(p, _)| p.display().to_string()).collect();
                Unready::new(
                    format!("{LIBRARY} not found"),
                    format!("{LIBRARY} not found at {} (NGX: {said})", places.join(" or ")),
                )
            }
            found => Unready::new(
                match init_result {
                    Some(result) => format!("DLSS unavailable: {:#x}", result as u32),
                    None => "DLSS unavailable here".to_owned(),
                },
                match found {
                    // (NGX's own words for it guess that the library is missing.)
                    Some((library, _)) => {
                        format!("DLSS is not available though its library is there, {} ({said})", library.display())
                    }
                    None => format!("DLSS is not available ({said})"),
                },
            ),
        }
    }
}

/// Where NGX looks for DLSS's library: in the program's folder (`program`),
/// then in the model folder, the one `COGNAC_DLSS_PATH` names (`named`) or
/// `dlss\` beside the program. A folder that does not exist is named too: it
/// is where the library belongs.
pub(super) fn library_places(program: Option<&Path>, named: Option<&str>) -> Vec<PathBuf> {
    let model = named.map(PathBuf::from).or_else(|| program.map(|p| p.join("dlss")));
    program.map(Path::to_path_buf).into_iter().chain(model).map(|folder| folder.join(LIBRARY)).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const NO_LIBRARY: i32 = 0xBAD0_0004_u32 as i32;

    fn program() -> &'static Path {
        Path::new(r"C:\Cognac\bin")
    }

    /// The short form of every reason, at the widest result.
    pub(in super::super) fn every_short() -> Vec<String> {
        let places = library_places(Some(program()), None);
        let places = |there| places.iter().map(|p| (p.clone(), there)).collect::<Vec<_>>();
        [
            Unready::no_device(),
            Unready::no_core("no NGX core (_nvngx.dll, nvngx.dll)".into()),
            Unready::other_core("the NGX core has no NVSDK_NGX_D3D12_CreateFeature".into()),
            Unready::init_refused(0xBAD0_0001, "_nvngx.dll"),
            Unready::unknown_layout(),
            Unready::no_capabilities(0xBAD0_0007),
            Unready::old_driver(),
            Unready::unavailable(Some(0), Some(NO_LIBRARY), &places(false)),
            Unready::unavailable(Some(0), Some(NO_LIBRARY), &places(true)),
            Unready::unavailable(None, None, &places(true)),
        ]
        .map(|unready| unready.short)
        .into()
    }

    #[test]
    fn the_library_is_looked_for_beside_the_program_and_in_the_model_folder() {
        let at = |program: Option<&str>, named| {
            library_places(program.map(Path::new), named).iter().map(|p| p.display().to_string()).collect::<Vec<_>>()
        };
        let bin = Some(r"C:\Cognac\bin");
        assert_eq!(at(bin, None), [r"C:\Cognac\bin\nvngx_dlss.dll", r"C:\Cognac\bin\dlss\nvngx_dlss.dll"]);
        assert_eq!(at(bin, Some(r"D:\models")), [r"C:\Cognac\bin\nvngx_dlss.dll", r"D:\models\nvngx_dlss.dll"]);
        assert_eq!(at(None, Some(r"D:\models")), [r"D:\models\nvngx_dlss.dll"]);
        assert_eq!(at(None, None), [""; 0]);
    }

    /// The plainest case of "N/A": the library was never put there.
    #[test]
    fn a_library_that_is_not_there_is_named_with_its_places() {
        let places: Vec<_> = library_places(Some(program()), None).into_iter().map(|p| (p, false)).collect();
        let Unready { short, why } = Unready::unavailable(Some(0), Some(NO_LIBRARY), &places);
        assert_eq!(short, "nvngx_dlss.dll not found");
        assert!(
            why.starts_with(r"nvngx_dlss.dll not found at C:\Cognac\bin\nvngx_dlss.dll or C:\Cognac\bin\dlss\nvngx_dlss.dll ("),
            "{why}"
        );
        // What NGX said stays with it.
        assert!(why.contains("SuperSampling.Available 0") && why.contains("0xbad00004 (FeatureNotFound"), "{why}");
    }

    /// With the library there the reason is another: NGX's, with the file.
    #[test]
    fn a_library_ngx_refuses_is_not_called_lost() {
        let mut places: Vec<_> = library_places(Some(program()), None).into_iter().map(|p| (p, false)).collect();
        places[1].1 = true;
        let Unready { short, why } = Unready::unavailable(Some(0), Some(0xBAD0_000B_u32 as i32), &places);
        assert_eq!(short, "DLSS unavailable: 0xbad0000b");
        assert!(
            why.starts_with(r"DLSS is not available though its library is there, C:\Cognac\bin\dlss\nvngx_dlss.dll ("),
            "{why}"
        );
        assert!(why.contains("UnableToInitializeFeature"), "{why}");
        // Its places unknown: NGX's word alone.
        let Unready { short, why } = Unready::unavailable(None, None, &[]);
        assert_eq!(short, "DLSS unavailable here");
        assert_eq!(why, "DLSS is not available (SuperSampling.Available not given, FeatureInitResult not given)");
    }

    #[test]
    fn a_refusal_keeps_ngxs_result() {
        let Unready { short, why } = Unready::init_refused(0xBAD0_0001, r"C:\drv\_nvngx.dll");
        assert_eq!(short, "NGX init refused: 0xbad00001");
        assert!(why.contains("FeatureNotSupported") && why.ends_with(r"core C:\drv\_nvngx.dll)"), "{why}");
        assert!(Unready::no_capabilities(0xBAD0_0007).why.contains("NotInitialized"));
    }
}
