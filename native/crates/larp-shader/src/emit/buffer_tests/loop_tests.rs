//! The title's loops run until the title's own test ends them: with [`lower::LOOP_LIMIT`] as it is, a translated program has no
//! counter, no compare and no way out of ours. Each program here is also translated with the limit a diagnostics build can name,
//! which shows that the count below sees one.
//!
//! `CONGAC_LOOPS_TO=folder` writes the programs down, for a run on a card.

use super::*;

const S_ADD_S12_1: u32 = 0x810C_810C; // s_add_i32 s12, s12, 1
const V_ADD_V5_1: u32 = 0x4A0A_0A81; // v_add_nc_u32 v5, 1, v5
const V_MOV_V0_V5: u32 = 0x7E00_0305;
const CLEAR: [u32; 2] = [0xBE8C_0380, 0x7E0A_0280]; // s_mov_b32 s12, 0; v_mov_b32 v5, 0

fn back(opcode: u32, words: usize) -> u32 {
    0xBF80_0000 | opcode << 16 | (-(words as i32) & 0xffff) as u32
}
const SCC1: u32 = 5;
const ALWAYS: u32 = 2;

/// Counts in v5 how often it runs: to a number of its own, or to the one in s0.
fn counted(passes: Option<u32>) -> Vec<u32> {
    let mut body = CLEAR.to_vec();
    let inside = [V_ADD_V5_1, S_ADD_S12_1];
    body.extend(inside);
    match passes {
        Some(n) => body.extend([0xBF0A_FF0C, n, back(SCC1, 5)]), // s_cmp_lt_u32 s12, n
        None => body.extend([0xBF0A_000C, back(SCC1, 4)]),        // s_cmp_lt_u32 s12, s0
    }
    body.push(V_MOV_V0_V5);
    body
}

/// s0 passes of s1 passes each.
fn nested() -> Vec<u32> {
    let mut body = CLEAR.to_vec();
    body.extend([
        0xBE8D_0380, // s_mov_b32 s13, 0
        V_ADD_V5_1,
        0x810D_810D, // s_add_i32 s13, s13, 1
        0xBF0A_010D, // s_cmp_lt_u32 s13, s1
        back(SCC1, 4),
        S_ADD_S12_1,
        0xBF0A_000C, // s_cmp_lt_u32 s12, s0
        back(SCC1, 8),
        V_MOV_V0_V5,
    ]);
    body
}

/// Each lane by itself, s0 passes and one for every lane in front of it.
fn divergent() -> Vec<u32> {
    let mut body = LANE_NUMBER.to_vec();
    body.extend([
        0x4A12_0A00, // v_add_nc_u32 v9, s0, v5
        0x7E0A_0280, // v_mov_b32 v5, 0
        0xBE8E_047E, // s_mov_b64 s[14:15], exec
        V_ADD_V5_1,
        0x7DA2_1305, // v_cmpx_lt_u32 v5, v9
        0xBF89_FFFD, // s_cbranch_execnz to the sum
        0xBEFE_040E, // s_mov_b64 exec, s[14:15]
        V_MOV_V0_V5,
    ]);
    body
}

/// An assertion of the title's: where s0 is 0 it stands still for good.
fn without_end() -> Vec<u32> {
    vec![0xBF06_8000, 0xBF84_0001, back(ALWAYS, 1), 0x7E00_0201] // s_cmp_eq_u32 s0, 0; s_cbranch_scc0 past; s_branch itself; v_mov_b32 v0, s1
}

fn made(body: &[u32], limit: Option<u32>) -> (HostShader, usize) {
    let native = compute(body, 0);
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("IR");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let io = io::raise(&p, &native).expect("IO");
    let run = || (super::super::emit(&EMPTY, &native, &p, &st, &io, &res).expect("translation"), lower::GUARDS.take());
    lower::GUARDS.set(0);
    match limit {
        Some(n) => super::super::with_loop_limit(n, run),
        None => run(),
    }
}

fn every_loop() -> Vec<(String, Vec<u32>)> {
    let edges = [127, 128, 129, 255, 256, 257, 4095, 4096, 4097, 65535, 65536, 65537, 3_000_000];
    let mut all: Vec<_> = edges.iter().map(|&n| (format!("counted-{n}"), counted(Some(n)))).collect();
    all.extend([("told".to_owned(), counted(None)), ("nested".to_owned(), nested()), ("divergent".to_owned(), divergent())]);
    all
}

#[test]
fn no_loop_of_the_title_has_a_limit() {
    assert_eq!(lower::LOOP_LIMIT, 0);
    for (name, body) in every_loop() {
        let (shader, guards) = made(&body, None);
        assert_eq!(guards, 0, "{name}");
        validate(&shader);
        if let Some(to) = std::env::var_os("CONGAC_LOOPS_TO") {
            std::fs::write(std::path::Path::new(&to).join(format!("{name}.dxil")), &shader.dxil).unwrap();
        }
    }
}

#[test]
fn a_limit_of_a_diagnostics_build_is_seen() {
    for (name, body) in every_loop() {
        let (with, guards) = made(&body, Some(4096));
        if name.starts_with("counted-") {
            continue; // (One that counts to a number of its own needs none even there.)
        }
        assert!(guards > 0, "{name}");
        assert_ne!(with.dxil, made(&body, None).0.dxil, "{name}");
    }
}

/// DXIL has no loop without a way out. Such a one of the title's ends its lanes, and the program is valid.
#[test]
fn a_loop_nothing_can_end_is_still_a_program() {
    let (shader, guards) = made(&without_end(), None);
    assert_eq!(guards, 0);
    validate(&shader);
}
