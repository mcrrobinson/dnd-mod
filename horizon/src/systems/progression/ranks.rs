//! The values an ability has at each rank (Java `Ranks`), declared once by the class's skills and
//! read on both sides: when it fires and in the skill tree tooltip.
//!
//! ```ignore
//! static RAGE: LazyLock<Ranks> = LazyLock::new(|| Ranks::of("barbarian.rage")
//!     .value("Strength", &[1, 2, 2, 3]).seconds("Duration", &[8.0, 10.0, 12.0, 12.0]));
//! let ticks = RAGE.ticks(progress.rank(RAGE.skill()), "Duration");
//! ```
//!
//! Every list has one value per rank, so its length is the maximum rank. Each rank above 1 costs
//! [`POINT_COST`] skill points and needs a class level: by default rank 2 at 3, rank 3 at 6 and
//! rank 4 at 9 (`levels` overrides them).

/// Skill points each rank above 1 costs.
pub const POINT_COST: i32 = 1;
/// Default class level needed for each rank; the index is the rank.
pub const DEFAULT_LEVELS: [i32; 5] = [0, 0, 3, 6, 9];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Level,
    Seconds,
    Amount,
    Percent,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
struct Stat {
    name: String,
    format: Format,
    unit: String,
    values: Vec<f64>,
    texts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ranks {
    skill: String,
    stats: Vec<Stat>,
    max_rank: i32,
    levels: Vec<i32>,
}

impl Ranks {
    /// Starts the ranks of a skill, by node id.
    pub fn of(skill: &str) -> Self {
        Self {
            skill: skill.to_owned(),
            stats: Vec::new(),
            max_rank: 0,
            levels: DEFAULT_LEVELS.to_vec(),
        }
    }

    /// An effect level, shown in roman numerals ("Strength II"). Read it with [`Self::amplifier`].
    pub fn value(self, name: &str, per_rank: &[i32]) -> Self {
        let values = per_rank.iter().map(|v| f64::from(*v)).collect();
        self.add(name, Format::Level, "", values, Vec::new())
    }

    /// A duration in seconds ("12 s"). Read it in ticks with [`Self::ticks`].
    pub fn seconds(self, name: &str, per_rank: &[f64]) -> Self {
        self.add(name, Format::Seconds, "", per_rank.to_vec(), Vec::new())
    }

    /// A plain number with an optional unit ("Reach 6 blocks").
    pub fn amount(self, name: &str, unit: &str, per_rank: &[f64]) -> Self {
        self.add(name, Format::Amount, unit, per_rank.to_vec(), Vec::new())
    }

    /// A percentage, declared as e.g. 25 for 25%. [`Self::get`] returns 25; [`Self::fraction`] 0.25.
    pub fn percent(self, name: &str, per_rank: &[f64]) -> Self {
        self.add(name, Format::Percent, "", per_rank.to_vec(), Vec::new())
    }

    /// Text shown as-is in the tooltip.
    pub fn text(self, name: &str, per_rank: &[&str]) -> Self {
        let texts = per_rank.iter().map(|s| (*s).to_owned()).collect();
        self.add(name, Format::Text, "", vec![0.0; per_rank.len()], texts)
    }

    /// A number of ranks with nothing to show.
    pub fn ranks(mut self, count: i32) -> Self {
        self.check_count(count);
        self
    }

    /// Class level needed for ranks 2 and up, replacing the default 3, 6, 9.
    pub fn levels(mut self, for_rank2_up: &[i32]) -> Self {
        let mut levels = vec![0, 0];
        levels.extend_from_slice(for_rank2_up);
        self.levels = levels;
        self
    }

    fn add(
        mut self,
        name: &str,
        format: Format,
        unit: &str,
        values: Vec<f64>,
        texts: Vec<String>,
    ) -> Self {
        self.check_count(values.len() as i32);
        self.stats.push(Stat {
            name: name.to_owned(),
            format,
            unit: unit.to_owned(),
            values,
            texts,
        });
        self
    }

    fn check_count(&mut self, count: i32) {
        assert!(
            count >= 1 && (self.max_rank == 0 || count == self.max_rank),
            "{}: every rank list needs {} values, got {count}",
            self.skill,
            self.max_rank
        );
        self.max_rank = count;
    }

    /// Problems with the declaration; checked when the trees are indexed.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_rank > 1 && self.levels.len() as i32 <= self.max_rank {
            return Err(format!(
                "{} has {} ranks but no level for rank {}; set them with levels(...)",
                self.skill,
                self.max_rank,
                self.levels.len()
            ));
        }
        Ok(())
    }

    pub fn skill(&self) -> &str {
        &self.skill
    }

    pub fn max_rank(&self) -> i32 {
        self.max_rank
    }

    /// Class level needed to reach this rank.
    pub fn level_for(&self, rank: i32) -> i32 {
        level_for(Some(self), rank)
    }

    pub fn get(&self, rank: i32, name: &str) -> f64 {
        let index = (rank.clamp(1, self.max_rank.max(1)) - 1) as usize;
        self.stat(name).values[index]
    }

    pub fn get_int(&self, rank: i32, name: &str) -> i32 {
        self.get(rank, name).round() as i32
    }

    /// A [`Self::seconds`] value in ticks.
    pub fn ticks(&self, rank: i32, name: &str) -> i32 {
        (self.get(rank, name) * 20.0).round() as i32
    }

    /// A [`Self::value`] as a status effect amplifier (level I is amplifier 0).
    pub fn amplifier(&self, rank: i32, name: &str) -> i32 {
        self.get(rank, name) as i32 - 1
    }

    /// A [`Self::percent`] value as a fraction.
    pub fn fraction(&self, rank: i32, name: &str) -> f64 {
        self.get(rank, name) / 100.0
    }

    fn stat(&self, name: &str) -> &Stat {
        self.stats
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{} has no rank value {name}", self.skill))
    }

    /// The values at a rank, e.g. "Strength II, 12 s". Empty if there are none.
    pub fn describe(&self, rank: i32) -> String {
        let index = (rank.clamp(1, self.max_rank.max(1)) - 1) as usize;
        self.stats
            .iter()
            .map(|stat| {
                let value = stat.values[index];
                match stat.format {
                    Format::Level => format!("{} {}", stat.name, roman(value as i32)),
                    Format::Seconds if stat.name == "Duration" => format!("{} s", number(value)),
                    Format::Seconds => format!("{} {} s", stat.name, number(value)),
                    Format::Amount if stat.unit.is_empty() => {
                        format!("{} {}", stat.name, number(value))
                    }
                    Format::Amount => format!("{} {} {}", stat.name, number(value), stat.unit),
                    Format::Percent => format!("{} {}%", stat.name, number(value)),
                    Format::Text => stat.texts[index].clone(),
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Class level needed to reach `rank` of a skill with these ranks (`None`: the defaults).
pub fn level_for(ranks: Option<&Ranks>, rank: i32) -> i32 {
    let levels: &[i32] = ranks.map_or(&DEFAULT_LEVELS, |r| &r.levels);
    usize::try_from(rank)
        .ok()
        .and_then(|r| levels.get(r).copied())
        .unwrap_or(i32::MAX)
}

fn number(value: f64) -> String {
    if value == value.round() {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

const ROMAN: [&str; 11] = [
    "", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X",
];

pub fn roman(value: i32) -> String {
    usize::try_from(value)
        .ok()
        .and_then(|v| ROMAN.get(v))
        .map_or_else(|| value.to_string(), |s| (*s).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rage_ranks() {
        let rage = Ranks::of("barbarian.rage")
            .value("Strength", &[1, 2, 2, 3])
            .seconds("Duration", &[8.0, 10.0, 12.0, 12.0]);
        assert_eq!(rage.max_rank(), 4);
        assert_eq!(rage.amplifier(4, "Strength"), 2);
        assert_eq!(rage.ticks(1, "Duration"), 160);
        assert_eq!(rage.ticks(9, "Duration"), 240);
        assert_eq!(rage.describe(2), "Strength II, 10 s");
        assert_eq!(rage.level_for(3), 6);
        assert_eq!(rage.level_for(5), i32::MAX);
        assert!(rage.validate().is_ok());
        let long = Ranks::of("x").ranks(5);
        assert!(long.validate().is_err());
        assert!(long.levels(&[2, 4, 6, 8]).validate().is_ok());
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(roman(3), "III");
        assert_eq!(roman(12), "12");
    }
}
