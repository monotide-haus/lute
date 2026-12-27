//! The registered codes, joined from their files in code order.

mod errors_a_to_l;
mod errors_m_to_z;
mod warnings;

use super::Code;

const PARTS: [&[Code]; 3] = [errors_a_to_l::CODES, errors_m_to_z::CODES, warnings::CODES];

const LEN: usize = PARTS[0].len() + PARTS[1].len() + PARTS[2].len();

const fn joined() -> [Code; LEN] {
    let mut out = [PARTS[0][0]; LEN];
    let mut at = 0;
    let mut part = 0;
    while part < PARTS.len() {
        let mut i = 0;
        while i < PARTS[part].len() {
            out[at] = PARTS[part][i];
            at += 1;
            i += 1;
        }
        part += 1;
    }
    out
}

pub(crate) const CODES: &[Code] = &joined();
