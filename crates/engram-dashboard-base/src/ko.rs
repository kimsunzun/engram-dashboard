// hangul-ok-begin
//! Korean particles after a variable value (ADR-0509): the particle follows the value's last character, with the pair form as fallback.
//!
//! Rule: drop trailing closing marks ([`CLOSING_MARKS`]), take the last character, then a complete Hangul syllable picks by its final
//!   consonant (a ㄹ final takes 로 for 으로/로), an ASCII digit by its Korean reading (finals on 0 1 3 6 7 8, ㄹ on 1 7 8), anything
//!   else — Latin letters, symbols, emoji, an empty value — the pair form 을(를) · 이(가) · 은(는) · (으)로. No pronunciation table:
//!   the values are user-typed names.
//! ★One rule in two languages★: the frontend twin is `src/i18n/koParticle.ts`; both are tested against `ko_particle_cases.tsv` (this
//!   folder) — a change to the rule changes both and that table.
// ADR-0509

/// Trailing marks read through before the last character (a value shown between 「 」 or “ ”). The ASCII `"` is not one — a caller
///   that quotes a value with it passes the value inside the quotes.
pub const CLOSING_MARKS: [char; 5] = ['」', '”', '’', ')', ']'];

/// The particle pairs the rule knows, by what the particle marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Particle {
    /// 을/를
    Object,
    /// 이/가
    Subject,
    /// 은/는
    Topic,
    /// 으로/로
    Direction,
}

/// What the last character says about the final consonant.
enum Final {
    None,
    Rieul,
    Other,
    Unknown,
}

fn final_of(value: &str) -> Final {
    match value.trim_end_matches(CLOSING_MARKS).chars().next_back() {
        Some(c @ '\u{AC00}'..='\u{D7A3}') => match (u32::from(c) - 0xAC00) % 28 {
            0 => Final::None,
            8 => Final::Rieul,
            _ => Final::Other,
        },
        // Korean readings: 영 일 이 삼 사 오 육 칠 팔 구.
        Some('2' | '4' | '5' | '9') => Final::None,
        Some('1' | '7' | '8') => Final::Rieul,
        Some('0' | '3' | '6') => Final::Other,
        _ => Final::Unknown,
    }
}

/// The form of `particle` that follows `value` — append it right after the value as shown (its closing marks included).
pub fn particle(value: &str, particle: Particle) -> &'static str {
    let last = final_of(value);
    match (particle, last) {
        (Particle::Object, Final::None) => "를",
        (Particle::Object, Final::Rieul | Final::Other) => "을",
        (Particle::Object, Final::Unknown) => "을(를)",
        (Particle::Subject, Final::None) => "가",
        (Particle::Subject, Final::Rieul | Final::Other) => "이",
        (Particle::Subject, Final::Unknown) => "이(가)",
        (Particle::Topic, Final::None) => "는",
        (Particle::Topic, Final::Rieul | Final::Other) => "은",
        (Particle::Topic, Final::Unknown) => "은(는)",
        (Particle::Direction, Final::None | Final::Rieul) => "로",
        (Particle::Direction, Final::Other) => "으로",
        (Particle::Direction, Final::Unknown) => "(으)로",
    }
}

#[cfg(test)]
mod tests {
    use super::{particle, Particle};

    /// The shared case table: `value<TAB>을/를<TAB>이/가<TAB>은/는<TAB>으로/로` per line, `#` lines skipped.
    const CASES: &str = include_str!("ko_particle_cases.tsv");

    fn cases() -> Vec<Vec<&'static str>> {
        CASES
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| line.split('\t').collect())
            .collect()
    }

    #[test]
    fn every_case_of_the_shared_table_picks_its_four_forms() {
        let cases = cases();
        assert!(
            cases.len() >= 30,
            "the table was read: {} cases",
            cases.len()
        );
        for case in cases {
            assert_eq!(case.len(), 5, "{case:?}");
            let value = case[0];
            let got = [
                Particle::Object,
                Particle::Subject,
                Particle::Topic,
                Particle::Direction,
            ]
            .map(|p| particle(value, p));
            assert_eq!(got, [case[1], case[2], case[3], case[4]], "{value:?}");
        }
    }

    #[test]
    fn every_hangul_syllable_picks_by_its_final_and_rieul_takes_ro() {
        for code in 0xAC00..=0xD7A3u32 {
            let syllable = char::from_u32(code).unwrap().to_string();
            let jong = (code - 0xAC00) % 28;
            let has_final = jong != 0;
            assert_eq!(
                particle(&syllable, Particle::Object),
                if has_final { "을" } else { "를" }
            );
            assert_eq!(
                particle(&syllable, Particle::Subject),
                if has_final { "이" } else { "가" }
            );
            assert_eq!(
                particle(&syllable, Particle::Topic),
                if has_final { "은" } else { "는" }
            );
            assert_eq!(
                particle(&syllable, Particle::Direction),
                if has_final && jong != 8 {
                    "으로"
                } else {
                    "로"
                }
            );
        }
    }
}
// hangul-ok-end
