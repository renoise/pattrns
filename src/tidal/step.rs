#[cfg(test)]
use std::fmt::Display;
use std::{collections::HashSet, rc::Rc};

type Fraction = num_rational::Rational32;
use num_traits::FromPrimitive;

// -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Var(Rc<str>),
    Single(Single),
    Subdivision(Subdivision),
    Polymeter(Polymeter),
    Stack(Stack),
    Choices(Choices),
    SpeedExpression(SpeedExpression),
    Replicated(Replicated),
    Weighted(Weighted),
    Targeted(Targeted),
    Degrade(Degraded),
    Bjorklund(Bjorklund),
    Ranged(Ranged),
    Repeat,
}

impl Default for Step {
    fn default() -> Self {
        Self::Single(Single::default())
    }
}

impl Step {
    pub fn constant(constant: Constant, string: Option<&str>) -> Self {
        Self::Single(Single {
            value: constant,
            string: Rc::from(string.unwrap_or_default()),
        })
    }

    fn get_vars(&self, vars: &mut HashSet<Rc<str>>) {
        match self {
            Step::Var(name) => {
                vars.insert(Rc::clone(name));
            }
            Step::Single(_s) => (),
            Step::Polymeter(pm) => {
                pm.stack.iter().for_each(|s| s.get_vars(vars));
                if let Some(c) = pm.count.as_ref() {
                    c.get_vars(vars)
                }
            }
            Step::Subdivision(sd) => sd.steps.iter().for_each(|s| s.get_vars(vars)),
            Step::Choices(cs) => cs.choices.iter().for_each(|s| s.get_vars(vars)),
            Step::Stack(st) => st.stack.iter().for_each(|s| s.get_vars(vars)),
            Step::SpeedExpression(e) => {
                e.step.get_vars(vars);
                e.mult.get_vars(vars);
            }
            Step::Weighted(e) => {
                e.step.get_vars(vars);
                e.weight.get_vars(vars);
            }
            Step::Replicated(e) => {
                e.step.get_vars(vars);
                e.repeats.get_vars(vars);
            }
            Step::Degrade(e) => {
                e.step.get_vars(vars);
                e.chance.get_vars(vars);
            }
            Step::Targeted(e) => {
                e.step.get_vars(vars);
                e.target.get_vars(vars);
            }
            Step::Bjorklund(b) => {
                b.steps.get_vars(vars);
                b.pulses.get_vars(vars);
                if let Some(rotation) = &b.rotation {
                    rotation.get_vars(vars);
                }
            }
            Step::Ranged(r) => {
                r.start.get_vars(vars);
                r.end.get_vars(vars);
            }
            Step::Repeat => (),
        }
    }

    pub fn collect_vars(&self) -> HashSet<Rc<str>> {
        let mut vars = HashSet::new();
        self.get_vars(&mut vars);
        vars
    }

    pub fn rest() -> Self {
        Self::Single(Single {
            value: Constant::Rest,
            string: Rc::from("~"),
        })
    }

    pub fn subdivision(steps: Vec<Self>) -> Self {
        Self::Subdivision(Subdivision { steps })
    }

    pub fn alternating(steps: Vec<Self>) -> Self {
        Self::polymeter(
            vec![steps],
            Some(Self::constant(Constant::Integer(1), None)),
        )
    }
    pub fn polymeter(stack: Vec<Vec<Self>>, count: Option<Self>) -> Self {
        Self::Polymeter(Polymeter {
            stack: stack.into_iter().map(Self::subdivision).collect(),
            count: count.map(Box::new),
        })
    }

    pub fn static_range(start: i32, end: i32) -> Self {
        let length = (start - end).abs();
        let range = if start <= end {
            Box::new(start..=end) as Box<dyn Iterator<Item = i32>>
        } else {
            Box::new((end..=start).rev()) as Box<dyn Iterator<Item = i32>>
        };

        Step::Weighted(Weighted {
            weight: Box::new(Step::constant(Constant::Integer(length), None)),
            step: Box::new(Step::Subdivision(Subdivision {
                steps: {
                    range
                        .map(|i| {
                            Step::Single(Single {
                                value: Constant::Integer(i),
                                string: Rc::from(i.to_string()),
                            })
                        })
                        .collect()
                },
            })),
        })
    }

    #[cfg(test)]
    pub fn inner_steps(&self) -> Vec<&Step> {
        match self {
            Step::Var(_) => vec![],
            Step::Single(_s) => vec![],
            Step::Polymeter(p) => p.stack.iter().collect(),
            Step::Subdivision(sd) => sd.steps.iter().collect(),
            Step::Choices(cs) => cs.choices.iter().collect(),
            Step::Stack(st) => st.stack.iter().collect(),
            Step::SpeedExpression(e) => vec![&e.step, &e.mult],
            Step::Weighted(e) => vec![&e.step, &e.weight],
            Step::Replicated(e) => vec![&e.step, &e.repeats],
            Step::Degrade(e) => vec![&e.step, &e.chance],
            Step::Targeted(e) => vec![&e.step, &e.target],
            Step::Bjorklund(b) => {
                if let Some(rotation) = &b.rotation {
                    vec![&b.left, &b.steps, &b.pulses, &**rotation]
                } else {
                    vec![&b.left, &b.steps, &b.pulses]
                }
            }
            Step::Ranged(r) => vec![&r.start, &r.end],
            Step::Repeat => vec![],
        }
    }

    #[cfg(test)]
    pub fn print_steps(step: &Step, level: usize) {
        use crate::tidal::parse::indent_lines;

        let name = match step {
            Step::Var(name) => format!("Var {name:?}"),
            Step::Single(s) => match &s.value {
                Constant::Pitch(_p) => format!("{:?} {}", s.value, s.string),
                _ => format!("{:?} {:?}", s.value, s.string),
            },
            Step::Subdivision(sd) => format!("Subdivision [{}]", sd.steps.len()),
            Step::Polymeter(pm) => format!("Polymeter {{{:?}}}", pm.count),
            Step::Choices(cs) => format!("Choices |{}|", cs.choices.len()),
            Step::Stack(st) => format!("Stack ({})", st.stack.len()),
            Step::SpeedExpression(e) => format!("Speed Expression {:?}", e.op),
            Step::Weighted(we) => format!("Weight Expression {:?}", we.weight),
            Step::Replicated(we) => format!("Replicate Expression {:?}", we.repeats),
            Step::Targeted(e) => format!("Target Expression {:?}", e.kind),
            Step::Degrade(d) => format!("Degrade ? {:?}", d.chance),
            Step::Bjorklund(_b) => format!("Bjorklund {}", ""),
            Step::Ranged(_) => "Ranged".to_string(),
            Step::Repeat => "Repeat".to_string(),
        };
        println!("{} {}", indent_lines(level), name);
        for step in step.inner_steps() {
            Self::print_steps(step, level + 1)
        }
    }
}

// -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Single {
    pub value: Constant,
    pub string: Rc<str>,
}

impl Default for Single {
    fn default() -> Self {
        Single {
            value: Constant::Null,
            string: Rc::from(""),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Subdivision {
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Polymeter {
    // a list of exclusively Subdivision steps
    pub stack: Vec<Step>,
    pub count: Option<Box<Step>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub choices: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub stack: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpeedOp {
    Fast(), // *
    Slow(), // /
    Fit(Fraction),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Operator {
    Speed(SpeedOp),
    Replicate(), // !
    Weight(),    // @
    Target(),    // :
    Bjorklund(), // (p,s,r)
    Degrade(),   // ?
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeedExpression {
    pub op: SpeedOp,
    pub step: Box<Step>,
    pub mult: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weighted {
    pub step: Box<Step>,
    pub weight: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Replicated {
    pub step: Box<Step>,
    pub repeats: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Degraded {
    pub step: Box<Step>,
    pub chance: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Targeted {
    pub(crate) step: Box<Step>,
    pub kind: Option<TargetKind>,
    pub target: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bjorklund {
    pub left: Box<Step>,
    pub steps: Box<Step>,
    pub pulses: Box<Step>,
    pub rotation: Option<Box<Step>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ranged {
    pub start: Box<Step>,
    pub end: Box<Step>,
}

// -------------------------------------------------------------------------------------------------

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
