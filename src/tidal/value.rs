use num_traits::FromPrimitive;
#[cfg(test)]
use std::fmt::Display;
use std::rc::Rc;

// -------------------------------------------------------------------------------------------------

type Fraction = num_rational::Rational32;

/// Sample/instrument target information for cycle events.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Index(i32),
    NamedFloat(Rc<str>, f64),
    Named(Rc<str>),
}

/// The kind of target used for target assignments
#[derive(Clone, Debug, PartialEq)]
pub enum TargetKind {
    Index,
    Named(Rc<str>),
}

impl Target {
    pub fn equal_key(&self, other: &Self) -> bool {
        match (self, other) {
            // both are indices: compare index values
            (Self::Index(_), Self::Index(_)) => true,
            // both are names: compare names only
            (Self::NamedFloat(a, _), Self::NamedFloat(b, _)) => a == b,
            _ => false,
        }
    }

    pub fn to_integer(&self) -> Option<i32> {
        match self {
            Target::Index(i) => Some(*i),
            _ => None,
        }
    }

    pub fn named_float(name: &str, float: f64) -> Self {
        Self::NamedFloat(Rc::from(name), float)
    }
}

impl Target {
    pub fn from_index(index: i32) -> Self {
        Self::Index(index)
    }

    pub fn from_name(str: Rc<str>) -> Self {
        Self::Named(str)
    }
}

// -------------------------------------------------------------------------------------------------

/// Pitch with note and octave information for cycle events.
#[derive(Clone, Debug, PartialEq)]
pub struct Pitch {
    pub note: u8,
    pub octave: u8,
}

impl Pitch {
    pub fn midi_note(&self) -> u8 {
        (self.octave as u32 * 12 + self.note as u32).min(0x7f) as u8
    }
}

impl Pitch {
    pub fn as_note_value(note: char) -> Option<u8> {
        match note {
            'c' => Some(0),
            'd' => Some(2),
            'e' => Some(4),
            'f' => Some(5),
            'g' => Some(7),
            'a' => Some(9),
            'b' => Some(11),
            _ => None,
        }
    }
}

#[cfg(test)]
impl Display for Pitch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = match self.note {
            0 => "c",
            1 => "c#",
            2 => "d",
            3 => "d#",
            4 => "e",
            5 => "f",
            6 => "f#",
            7 => "g",
            8 => "g#",
            9 => "a",
            10 => "a#",
            11 => "b",
            _ => "",
        };
        if self.octave == 4 {
            f.write_str(n)
        } else {
            f.write_fmt(format_args!("{}{}", n, self.octave))
        }
    }
}

// -------------------------------------------------------------------------------------------------

/// Possible types of values that are emitted by a [`Cycle`].
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Constant {
    Null,
    #[default]
    Rest,
    Hold,
    Float(f64),
    Integer(i32),
    Pitch(Pitch),
    Chord(Pitch, Rc<str>),
    Target(Target),
    Name(Rc<str>),
}
impl Constant {
    pub fn parse_integer(str: &str) -> Result<i32, String> {
        if let Some(hex) = str.strip_prefix("0x").or(str.strip_prefix("0X")) {
            i32::from_str_radix(hex, 16).map_err(|err| err.to_string())
        } else if let Some(hex) = str.strip_prefix("-0x").or(str.strip_prefix("-0X")) {
            i32::from_str_radix(hex, 16)
                .map(|v| -v)
                .map_err(|err| err.to_string())
        } else {
            str.parse::<i32>().map_err(|err| err.to_string())
        }
    }

    pub fn parse_float(str: &str) -> Result<f64, String> {
        str.parse::<f64>().map_err(|err| err.to_string())
    }

    pub fn from_float(str: &str) -> Result<Self, String> {
        Self::parse_float(str).map(Self::Float)
    }

    pub fn from_integer(str: &str) -> Result<Self, String> {
        Self::parse_integer(str).map(Self::Integer)
    }

    pub fn to_integer(&self) -> Option<i32> {
        match &self {
            Self::Null => None,
            Self::Rest => None,
            Self::Hold => None,
            Self::Integer(i) => Some(*i),
            Self::Float(f) => Some(*f as i32),
            Self::Pitch(n) => Some(n.midi_note() as i32),
            Self::Chord(p, _m) => Some(p.midi_note() as i32),
            Self::Target(t) => t.to_integer(),
            Self::Name(_n) => None,
        }
    }

    pub fn to_float(&self) -> Option<f64> {
        match &self {
            Self::Null => None,
            Self::Float(f) => Some(*f),
            Self::Integer(i) => Some(*i as f64),
            Self::Pitch(n) => Some(n.midi_note() as f64),
            Self::Chord(n, _m) => Some(n.midi_note() as f64),
            Self::Target(t) => match t {
                Target::Index(i) => Some(*i as f64),
                Target::NamedFloat(_, f) => Some(*f),
                Target::Named(_) => None,
            },

            Self::Rest => None,
            Self::Hold => None,
            Self::Name(_n) => None,
        }
    }

    pub fn to_chance(&self) -> Option<f64> {
        match &self {
            Self::Null => None,
            Self::Rest => None,
            Self::Hold => None,
            Self::Integer(i) => Some((*i as f64).clamp(0.0, 100.0) / 100.0),
            Self::Float(f) => Some(f.clamp(0.0, 1.0)),
            Self::Pitch(p) => Some((p.midi_note() as f64).clamp(0.0, 128.0) / 128.0),
            Self::Chord(p, _m) => Some((p.midi_note() as f64).clamp(0.0, 128.0) / 128.0),
            Self::Target(t) => match t {
                Target::Index(i) => Some(*i as f64),
                Target::NamedFloat(_, f) => Some(f.clamp(0.0, 1.0)),
                Target::Named(_) => None,
            },
            Self::Name(_n) => None,
        }
    }

    pub fn to_fraction(&self) -> Option<Fraction> {
        self.to_float().and_then(Fraction::from_f64)
    }

    fn to_target_without_kind(&self, string: &Rc<str>) -> Option<Target> {
        match self {
            Self::Null => None,
            Self::Target(t) => Some(t.clone()),
            Self::Integer(i) => Some(Target::from_index(*i)),
            Self::Name(name) => Some(Target::from_name(Rc::clone(name))),
            Self::Float(_) | Self::Pitch(_) | Self::Chord(_, _) => {
                // pass unexpected values as raw string and let clients deal with conversions or errors
                Some(Target::from_name(Rc::clone(string)))
            }
            Self::Rest | Self::Hold => None,
        }
    }

    fn to_target_with_kind(&self, kind: &TargetKind) -> Option<Target> {
        match self {
            // inner targets override outer target
            Self::Target(t) => Some(t.clone()),
            // // TODO allow string values for target outputs as per #94
            // Self::Name(_name) => None,
            _ => match kind {
                TargetKind::Index => self.to_integer().map(Target::from_index),
                TargetKind::Named(name) => self
                    .to_float()
                    .map(|f| Target::NamedFloat(Rc::clone(name), f)),
            },
        }
    }
    pub fn to_target(&self, string: &Rc<str>, kind: Option<&TargetKind>) -> Option<Target> {
        kind.and_then(|kind| self.to_target_with_kind(kind))
            .or(self.to_target_without_kind(string))
    }
}
