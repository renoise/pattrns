use num_traits::FromPrimitive;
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
pub(crate) enum TargetKind {
    Index,
    Named(Rc<str>),
}

impl Target {
    pub(crate) fn to_integer(&self) -> Option<i32> {
        match self {
            Target::Index(i) => Some(*i),
            _ => None,
        }
    }

    pub(crate) fn equal_key(&self, other: &Self) -> bool {
        match (self, other) {
            // both are indices: compare index values
            (Self::Index(_), Self::Index(_)) => true,
            // both are names: compare names only
            (Self::NamedFloat(a, _), Self::NamedFloat(b, _)) => a == b,
            _ => false,
        }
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

// -------------------------------------------------------------------------------------------------

/// Possible types of values that are emitted by a [`crate::tidal::Cycle`].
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

    pub fn to_fraction(&self) -> Option<Fraction> {
        self.to_float().and_then(Fraction::from_f64)
    }

    pub(crate) fn to_chance(&self) -> Option<f64> {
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

    pub(crate) fn to_target(&self, string: &Rc<str>, kind: Option<&TargetKind>) -> Option<Target> {
        kind.and_then(|kind| self.to_target_with_kind(kind))
            .or(self.to_target_without_kind(string))
    }

    pub(crate) fn to_index(&self, len: usize) -> Option<usize> {
        match *self {
            Self::Float(float) | Self::Target(Target::NamedFloat(_, float)) => {
                Some((float.rem_euclid(1.0) * len as f64).floor() as usize)
            }
            _ => self
                .to_integer()
                .map(|int| (if int > 0 { int - 1 } else { 0 } as usize).rem_euclid(len)),
        }
    }

    fn to_target_without_kind(&self, string: &Rc<str>) -> Option<Target> {
        match self {
            Self::Null => None,
            Self::Target(t) => Some(t.clone()),
            Self::Integer(i) => Some(Target::Index(*i)),
            Self::Name(name) => Some(Target::Named(Rc::clone(name))),
            Self::Float(_) | Self::Pitch(_) | Self::Chord(_, _) => {
                // pass unexpected values as raw string and let clients deal with conversions or errors
                Some(Target::Named(Rc::clone(string)))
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
                TargetKind::Index => self.to_integer().map(Target::Index),
                TargetKind::Named(name) => self
                    .to_float()
                    .map(|f| Target::NamedFloat(Rc::clone(name), f)),
            },
        }
    }
}
