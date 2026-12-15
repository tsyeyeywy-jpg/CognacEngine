//! The four tracing programs of the ray-traced local shadows that append tiles to two lists
//! count the lanes that append in one ballot for each list. A second ballot of the same
//! condition behind the first lane's atomic add means the same in HLSL, but dxc moves it into
//! the branch around the add, where no lane sees them all, and tiles of the list are lost
//! (larpcity/larp #3958; the files say more).

use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn the_tile_lists_count_their_lanes_in_one_ballot() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    for hash in [
        "002e93a6cc2aa355", // CS_TraceShadowRays_Half
        "0e64f14fae060d04", // CS_TraceShadowRays_Quarter
        "96ccb14ef981fd85", // CS_TraceShadowRays_Eighth
        "dbdbf36298727135", // TraceShadowRays_FullAdaptive
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.hlsl"))).unwrap();
        let mut ballots = BTreeSet::new();
        let mut reused = 0;
        for line in text.lines().map(str::trim) {
            let Some((made, value)) = line.strip_prefix("uint4 ").and_then(|l| l.split_once(" = "))
            else {
                continue;
            };
            if let Some(of) = value.strip_prefix("WaveActiveBallot(") {
                let of = of.split(')').next().unwrap();
                // Ballots of `true` ask which lanes are here, at one place after another.
                assert!(of == "true" || ballots.insert(of), "{hash}: {line}");
            } else if value.starts_with('_') && value.contains("the ballot above") {
                // The place of a lane is counted in the ballot its count was taken from.
                let first = value.split(';').next().unwrap();
                assert!(
                    text.contains(&format!("uint4 {first} = WaveActiveBallot(")),
                    "{hash}: {made} of {first}"
                );
                reused += 1;
            }
        }
        assert_eq!(reused, 2, "{hash}");
    }
}
