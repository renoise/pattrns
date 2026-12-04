use std::{
    collections::{HashMap, HashSet},
    ops::Sub,
    rc::Rc,
};

// #[cfg(test)]
use std::fmt::Display;

use pest::{Parser, iterators::Pair};
use pest_derive::Parser;

use rand::{Rng, SeedableRng, rng};
use rand_xoshiro::Xoshiro256PlusPlus;

type Fraction = num_rational::Rational32;
use num_traits::{ConstOne, FromPrimitive, Signed, ToPrimitive, Zero};

use crate::{ParameterChangeEvent, rhythm::euclidean::euclidean};

// -------------------------------------------------------------------------------------------------

const OVERFLOW_ERROR: &str = "Internal error: integer overflow in cycle";

// -------------------------------------------------------------------------------------------------

type Vars = HashMap<Rc<str>, Step>;

/// public wrapper over a constant Step containing no variables
/// to be used as a variable for the main cycle
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SubCycle {
    step: Step,
}

impl SubCycle {
    pub fn from(input: &str) -> Result<SubCycle, String> {
        let cycle = Cycle::from(input)?;
        let vars = cycle.root.collect_vars();
        if vars.is_empty() {
            Ok(SubCycle { step: cycle.root })
        } else {
            Err(format!(
                "sub-cycles may not contain variables, found '{}'",
                vars.into_iter().collect::<Vec<_>>().join(",")
            ))
        }
    }
    pub fn rest() -> Self {
        Self::new(Step::constant(Constant::Rest, None))
    }
    pub fn float(f: f64) -> Self {
        Self::new(Step::constant(Constant::Float(f), None))
    }
    pub fn integer(i: i32) -> Self {
        Self::new(Step::constant(Constant::Integer(i), None))
    }
    fn new(step: Step) -> Self {
        Self { step }
    }
}

/// Tidal cycle mini notation parser and event generator.
#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    root: Step,
    event_limit: usize,
    input: String,
    source: Option<String>,
    seed: Option<u64>,
    state: CycleState,
    vars: Option<Vars>,
}

impl Cycle {
    /// Default value for the cycle's event limit option.
    const EVENT_LIMIT_DEFAULT: usize = 0x1000;

    /// Create a Cycle from a mini-notation string, using an unseeded random number generator
    /// and the default event limit setting.
    ///
    /// Returns a parse error, when the given string is not a valid mini notation expression.
    pub fn from(input: &str) -> Result<Self, String> {
        CycleParser::parse_from_rule(Rule::mini, input).and_then(|root_pair| {
            let root = CycleParser::step(root_pair)?;
            let input = input.to_string();
            let state = CycleState {
                events: 0,
                iteration: 0,
                rng: Xoshiro256PlusPlus::from_seed(rng().random()),
            };
            let seed = None;
            let source = None;
            let event_limit = Self::EVENT_LIMIT_DEFAULT;
            let vars = None;
            let cycle = Self {
                input,
                seed,
                source,
                root,
                state,
                event_limit,
                vars,
            };
            #[cfg(test)]
            {
                println!("\nCYCLE");
                cycle.print();
            }
            Ok(cycle)
        })
    }

    #[cfg(test)]
    fn constant_from(input: &str) -> Result<Constant, String> {
        CycleParser::parse_from_rule(Rule::constant_literal, input).and_then(|root| {
            let string = root.as_str();
            match CycleParser::single(root)? {
                Step::Single(single) => Ok(single.value),
                _ => Err(format!("single constant expected, found {}", string)),
            }
        })
    }

    /// Rebuild/configure a newly created cycle to use the given custom seed.
    pub fn with_seed(self, seed: u64) -> Self {
        debug_assert!(
            self.state.iteration == 0,
            "Should not reconfigure seed of running cycle"
        );
        Self {
            seed: Some(seed),
            ..self
        }
    }

    /// Rebuild/configure a newly created cycle with the given source hint.
    pub fn with_source(self, source: &str) -> Self {
        debug_assert!(
            self.state.iteration == 0,
            "Should not reconfigure source of running cycle"
        );
        Self {
            source: Some(source.to_string()),
            ..self
        }
    }

    /// Rebuild/configure cycle to use the given custom event count limit.
    pub fn with_event_limit(self, event_limit: usize) -> Self {
        Self {
            event_limit,
            ..self
        }
    }

    /// Get a custom cycle variable, as set with `set_var`.
    pub fn get_var(&self, name: &str) -> Option<SubCycle> {
        self.vars
            .as_ref()
            .and_then(|vars| vars.get(name).cloned().map(SubCycle::new))
    }

    /// Set or update a custom cycle variable.
    pub fn set_var(&mut self, name: &str, subcycle: SubCycle) {
        if let Some(vars) = self.vars.as_mut() {
            vars.insert(name.into(), subcycle.step);
        } else {
            let mut vars = HashMap::new();
            vars.insert(name.into(), subcycle.step);
            self.vars = Some(vars);
        }
    }

    /// Clear all custom cycle variables.
    pub fn clear_vars(&mut self) {
        self.vars = None
    }

    // How many times did the cycle run?
    pub fn iteration(&self) -> u32 {
        self.state.iteration
    }

    /// Check if a cycle may give different outputs between cycles.
    pub fn is_stateful(&self) -> bool {
        // TODO improve: * and / can change the output, <1> does not etc..
        self.input.contains(['<', '{', '|', '?', '/', '*', '$'])
    }

    /// When the cycle got created from a script source,
    /// return source string identifier (maybe a path), else None.
    pub fn source(&self) -> &Option<String> {
        &self.source
    }

    /// Query for the next iteration of output.
    ///
    /// Returns error when the number of generated events exceed the configured event limit.
    pub fn generate(&mut self) -> Result<Vec<Vec<Event>>, String> {
        let cycle = self.state.iteration;
        self.state.events = 0;
        if let Some(seed) = self.seed {
            self.state.rng = Xoshiro256PlusPlus::seed_from_u64(seed.wrapping_add(cycle as u64));
        }
        let mut events = Self::output(
            &self.root,
            &mut self.state,
            cycle,
            self.event_limit,
            false,
            self.vars.as_ref(),
        )?;
        self.state.iteration += 1;
        events.transform_spans(&Span::default());
        let channels = events.into_flat_channels();

        #[cfg(test)]
        {
            println!("\nOUTPUT");
            let channel_count = channels.len();
            for (ci, channel) in channels.iter().enumerate() {
                if channel_count > 1 {
                    println!(" /{}", ci);
                }
                for (i, event) in channel.iter().enumerate() {
                    println!("  │{:02}│ {}", i, event);
                }
            }
        }

        Ok(channels)
    }

    /// Move cycle iteration without generating any events.
    pub fn advance(&mut self) {
        self.state.iteration += 1;
    }

    /// reset state to initial state
    pub fn reset(&mut self) {
        self.state.iteration = 0;
        self.state.events = 0;
    }
}

/// Musical event with timing and value information within a [`Cycle`].
#[derive(Clone)]
pub struct Event {
    length: Fraction,
    span: Span,
    value: Constant,
    string: Rc<str>,
    targets: Vec<Target>,
}

use std::fmt::Debug;

impl Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_fmt(format_args!(
            "{:?} ({}) [{}]",
            self.string, self.length, self.span
        ))
    }
}
impl Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Events::Single(event) => f.write_fmt(format_args!("{:?}", event)),
            Events::Multi(m) => f.write_fmt(format_args!(
                "multi ({}) [{}]\n{:#?}",
                m.length, m.span, m.events
            )),
            Events::Poly(p) => f.write_fmt(format_args!(
                "multi ({}) [{}]\n{:#?}",
                p.length, p.span, p.channels
            )),
        }
        // f.debug_struct("Span").field("start", &self.start).field("end", &self.end).finish()
    }
}
impl Default for Event {
    fn default() -> Self {
        Self {
            length: Fraction::default(),
            span: Span::default(),
            value: Constant::default(),
            string: Rc::from("~"),
            targets: vec![],
        }
    }
}

impl Event {
    /// The step's value as string representation: Either the value name's original string value
    /// or the original value string, unparsed as fallback.
    pub fn as_str(&self) -> Rc<str> {
        match &self.value {
            // prefer `Name` over self.string, as the string may contain unresolved variables
            Constant::Name(name) => Rc::clone(name),
            _ => Rc::clone(&self.string),
        }
    }

    /// The step's original parsed value.
    pub fn value(&self) -> &Constant {
        &self.value
    }

    /// The step's time span.
    pub fn span(&self) -> &Span {
        &self.span
    }

    /// The step's length.
    pub fn length(&self) -> &Fraction {
        &self.length
    }

    /// The step's optional targets.
    pub fn targets(&self) -> &[Target] {
        &self.targets
    }
}

/// Time span for musical events within Cycles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    start: Fraction,
    end: Fraction,
}

// #[cfg(test)]
impl Display for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:.3} -> {:.3}", self.start, self.end)
    }
}

impl Span {
    pub fn start(&self) -> Fraction {
        self.start
    }

    pub fn end(&self) -> Fraction {
        self.end
    }

    pub fn length(&self) -> Fraction {
        self.end - self.start
    }
}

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

/// Pitch with note and octave information for cycle events.
#[derive(Clone, Debug, PartialEq)]
pub struct Pitch {
    note: u8,
    octave: u8,
}

impl Pitch {
    pub fn midi_note(&self) -> u8 {
        (self.octave as u32 * 12 + self.note as u32).min(0x7f) as u8
    }
}

// -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Step {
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

    #[cfg(test)]
    fn inner_steps(&self) -> Vec<&Step> {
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

    fn collect_vars(&self) -> HashSet<Rc<str>> {
        let mut vars = HashSet::new();
        self.get_vars(&mut vars);
        vars
    }

    fn rest() -> Self {
        Self::Single(Single {
            value: Constant::Rest,
            string: Rc::from("~"),
        })
    }

    fn subdivision(steps: Vec<Self>) -> Self {
        Self::Subdivision(Subdivision { steps })
    }

    fn alternating(steps: Vec<Self>) -> Self {
        Self::polymeter(
            vec![steps],
            Some(Self::constant(Constant::Integer(1), None)),
        )
    }
    fn polymeter(stack: Vec<Vec<Self>>, count: Option<Self>) -> Self {
        Self::Polymeter(Polymeter {
            stack: stack.into_iter().map(Self::subdivision).collect(),
            count: count.map(Box::new),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Single {
    value: Constant,
    string: Rc<str>,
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
struct Subdivision {
    steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Polymeter {
    // a list of exclusively Subdivision steps
    stack: Vec<Step>,
    count: Option<Box<Step>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Choices {
    choices: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Stack {
    stack: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
enum SpeedOp {
    Fast(), // *
    Slow(), // /
    Fit(Fraction),
}

#[derive(Clone, Debug, PartialEq)]
enum Operator {
    Speed(SpeedOp),
    Replicate(), // !
    Weight(),    // @
    Target(),    // :
    Bjorklund(), // (p,s,r)
    Degrade(),   // ?
}

impl Operator {
    fn parse(pair: Pair<Rule>) -> Result<Self, String> {
        match pair.as_rule() {
            Rule::op_degrade => Ok(Self::Degrade()),
            Rule::op_replicate => Ok(Self::Replicate()),
            Rule::op_weight => Ok(Self::Weight()),
            Rule::op_fast => Ok(Self::Speed(SpeedOp::Fast())),
            Rule::op_slow => Ok(Self::Speed(SpeedOp::Slow())),
            Rule::op_target => Ok(Self::Target()),
            Rule::op_bjorklund => Ok(Self::Bjorklund()),
            _ => Err(format!("unsupported operator: {:?}", pair.as_rule())),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SpeedExpression {
    op: SpeedOp,
    step: Box<Step>,
    mult: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Weighted {
    step: Box<Step>,
    weight: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Replicated {
    step: Box<Step>,
    repeats: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Degraded {
    step: Box<Step>,
    chance: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Targeted {
    step: Box<Step>,
    kind: Option<TargetKind>,
    target: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Bjorklund {
    left: Box<Step>,
    steps: Box<Step>,
    pulses: Box<Step>,
    rotation: Option<Box<Step>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Ranged {
    start: Box<Step>,
    end: Box<Step>,
}

// -------------------------------------------------------------------------------------------------

impl Target {
    fn from_index(index: i32) -> Self {
        Self::Index(index)
    }

    fn from_name(str: Rc<str>) -> Self {
        Self::Named(str)
    }
}

impl Pitch {
    fn parse(pair: Pair<Rule>) -> Pitch {
        let mut pitch = Pitch { note: 0, octave: 4 };
        let mut mark: i8 = 0;
        for p in pair.into_inner() {
            match p.as_rule() {
                Rule::note => {
                    if let Some(c) = String::from(p.as_str()).to_ascii_lowercase().chars().next() {
                        pitch.note = Self::as_note_value(c).unwrap_or(pitch.note)
                    }
                }
                Rule::octave => pitch.octave = p.as_str().parse::<u8>().unwrap_or(pitch.octave),
                Rule::mark => match p.as_str() {
                    "#" => mark = 1,
                    "b" => mark = -1,
                    _ => (),
                },
                _ => (),
            }
        }
        // maybe an error should be thrown instead of a silent clamp
        if pitch.note == 0 && mark == -1 {
            if pitch.octave > 0 {
                pitch.octave -= 1;
                pitch.note = 11;
            }
        } else if pitch.note == 11 && mark == 1 {
            if pitch.octave < 10 {
                pitch.note = 0;
                pitch.octave += 1;
            }
        } else {
            pitch.note = ((pitch.note as i8) + mark) as u8;
        }
        // pitch.note = pitch.note.clamp(0, 127);
        pitch
    }

    fn as_note_value(note: char) -> Option<u8> {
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

impl Constant {
    fn parse_integer(str: &str) -> Result<i32, String> {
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

    fn parse_float(str: &str) -> Result<f64, String> {
        str.parse::<f64>().map_err(|err| err.to_string())
    }

    fn from_float(str: &str) -> Result<Self, String> {
        Self::parse_float(str).map(Self::Float)
    }

    fn from_integer(str: &str) -> Result<Self, String> {
        Self::parse_integer(str).map(Self::Integer)
    }

    fn to_integer(&self) -> Option<i32> {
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

    fn to_float(&self) -> Option<f64> {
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

    fn to_chance(&self) -> Option<f64> {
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

    fn to_fraction(&self) -> Option<Fraction> {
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
    fn to_target(&self, string: &Rc<str>, kind: Option<&TargetKind>) -> Option<Target> {
        kind.and_then(|kind| self.to_target_with_kind(kind))
            .or(self.to_target_without_kind(string))
    }
}

impl Span {
    fn new(start: Fraction, end: Fraction) -> Self {
        Self { start, end }
    }

    /// transforms the span relative to an outer span.
    fn transform(&mut self, outer: &Span) {
        let outer_length = outer.length();
        let previous_length = self.length();
        self.start = outer.start + outer_length * self.start;
        self.end = self.start + outer_length * previous_length;
    }

    fn transformed(&self, parent: &Span) -> Self {
        let outer = parent.length();
        let start = parent.start + self.start * outer;
        Self {
            start,
            end: start + self.length() * outer,
        }
    }

    /// transforms the span to 0..1 based on an outer span
    /// assumes self is inside outer
    fn normalize(&mut self, outer: &Span) {
        let outer_length = outer.length();
        if outer_length != Fraction::ZERO {
            self.start = (self.start - outer.start) / outer_length;
            self.end = (self.end - outer.start) / outer_length;
        } else {
            self.start = Fraction::ZERO;
            self.end = Fraction::ZERO;
        }
    }

    fn reverse(&mut self, outer: &Span) {
        let len = self.length();
        let start = self.start - outer.start;
        self.end = outer.end.sub(start);
        self.start = self.end.sub(len);
    }

    fn whole_range(&self) -> std::ops::Range<u32> {
        let start = self.start.floor().to_u32().unwrap_or_default();
        let end = self.end.ceil().to_u32().unwrap_or_default();
        start..end
    }

    fn overlaps(&self, span: &Span) -> bool {
        self.start < span.end && span.start < self.end
    }

    fn includes(&self, span: &Span) -> bool {
        self.start <= span.start && span.start < self.end
    }

    /// Limit self to not extend beyond the target span
    /// this function assumes self.overlaps(span) is true
    fn crop(&mut self, span: &Span) {
        if self.start < span.start {
            self.start = span.start;
        }
        if self.end > span.end {
            self.end = span.end
        }
    }
}

impl Default for Span {
    fn default() -> Self {
        Span {
            start: Fraction::ZERO,
            end: Fraction::ONE,
        }
    }
}

impl Event {
    #[cfg(test)]
    fn at(start: Fraction, length: Fraction) -> Self {
        Self {
            length,
            span: Span {
                start,
                end: start + length,
            },
            string: Rc::from("~"),
            value: Constant::Rest,
            targets: vec![],
        }
    }

    #[cfg(test)]
    fn with_note(&self, note: u8, octave: u8) -> Self {
        let pitch = Pitch { note, octave };
        Self {
            value: Constant::Pitch(pitch.clone()),
            string: Rc::from(pitch.to_string()),
            ..self.clone()
        }
    }

    #[cfg(test)]
    fn with_chord(&self, note: u8, octave: u8, mode: &str) -> Self {
        let pitch = Pitch { note, octave };
        Self {
            value: Constant::Chord(pitch.clone(), Rc::from(mode)),
            string: Rc::from(format!("{}'{}", pitch, mode)),
            ..self.clone()
        }
    }

    #[cfg(test)]
    fn with_int(&self, i: i32) -> Self {
        Self {
            value: Constant::Integer(i),
            string: Rc::from(i.to_string()),
            ..self.clone()
        }
    }

    #[cfg(test)]
    fn with_name(&self, n: &'static str) -> Self {
        Self {
            value: Constant::Name(Rc::from(n)),
            string: Rc::from(n.to_string()),
            ..self.clone()
        }
    }

    #[cfg(test)]
    fn with_float(&self, f: f64) -> Self {
        Self {
            value: Constant::Float(f),
            string: Rc::from(f.to_string()),
            ..self.clone()
        }
    }

    #[cfg(test)]
    fn with_target(&self, target: Target) -> Self {
        Self {
            targets: vec![target],
            ..self.clone()
        }
    }

    #[cfg(test)]
    fn with_targets(&self, targets: Vec<Target>) -> Self {
        Self {
            targets,
            ..self.clone()
        }
    }

    fn extend(&mut self, next: &Event) {
        self.length += next.length;
        self.span.end = next.span.end
    }
}

impl PartialEq<Event> for Event {
    fn eq(&self, other: &Event) -> bool {
        // Don't compare self.string: compare interpreted values and target only.
        self.length == other.length
            && self.span == other.span
            && self.value == other.value
            && self.targets == other.targets
    }
}

#[cfg(test)]
impl Display for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_fmt(format_args!(
            "{} | {:?} {:?}",
            self.span, self.value, self.targets
        ))
    }
}

#[derive(Debug, Clone)]
struct MultiEvents {
    length: Fraction,
    span: Span,
    events: Vec<Events>,
}

#[derive(Debug, Clone)]
struct PolyEvents {
    length: Fraction,
    span: Span,
    channels: Vec<Events>,
}

#[derive(Clone)]
enum Events {
    Single(Event),
    Multi(MultiEvents),
    Poly(PolyEvents),
}

impl Events {
    fn empty() -> Events {
        Events::Single(Event {
            length: Fraction::ONE,
            span: Span::default(),
            string: Rc::from("~"),
            value: Constant::Rest,
            targets: vec![],
        })
    }

    fn named(name: &str) -> Self {
        Events::Single(Event {
            length: Fraction::ONE,
            span: Span::default(),
            string: Rc::from(name),
            value: Constant::Name(Rc::from(name)),
            targets: vec![],
        })
    }

    fn poly(channels: Vec<Events>, length: Fraction, span: Span) -> Self {
        match channels.len() {
            0 => Self::empty(),
            1 => channels.first().expect("len is 1").to_owned(),
            _ => Self::Poly(PolyEvents {
                length,
                span,
                channels,
            }),
        }
    }

    fn multi(events: Vec<Events>, length: Fraction, span: Span) -> Self {
        match events.len() {
            0 => Self::empty(),
            1 => events.first().expect("len is 1").to_owned(),
            _ => Self::Multi(MultiEvents {
                span,
                length,
                events,
            }),
        }
    }

    fn get_length(&self) -> Fraction {
        match self {
            Events::Single(s) => s.length,
            Events::Multi(m) => m.length,
            Events::Poly(p) => p.length,
        }
    }

    fn set_length(&mut self, length: Fraction) {
        match self {
            Events::Single(s) => s.length = length,
            Events::Multi(m) => m.length = length,
            Events::Poly(p) => p.length = length,
        }
    }

    fn with_length(mut self, length: Fraction) -> Self {
        self.set_length(length);
        self
    }

    fn first(&self) -> Option<&Event> {
        match self {
            Events::Single(s) => Some(s),
            Events::Multi(m) => m.events.first().and_then(Self::first),
            Events::Poly(p) => p.channels.first().and_then(Self::first),
        }
    }

    fn get_span(&self) -> Span {
        match self {
            Events::Single(s) => s.span,
            Events::Multi(m) => m.span,
            Events::Poly(p) => p.span,
        }
    }

    fn span_mut(&mut self) -> &mut Span {
        match self {
            Events::Single(s) => &mut s.span,
            Events::Multi(m) => &mut m.span,
            Events::Poly(p) => &mut p.span,
        }
    }

    /// Fits a list of events into a Span of 0..1
    fn subdivide_lengths(events: &mut [Events]) {
        let mut length = Fraction::ZERO;

        for e in events.iter_mut() {
            length += e.get_length();
        }
        let step_size = if length != Fraction::ZERO {
            Fraction::ONE / length
        } else {
            Fraction::ZERO
        };
        let mut start = Fraction::ZERO;
        for e in events.iter_mut() {
            match e {
                Events::Single(s) => {
                    s.length *= step_size;
                    s.span.start = start;
                    s.span.end = start + s.length;
                    start = s.span.end
                }
                Events::Multi(m) => {
                    m.length *= step_size;
                    m.span.start = start;
                    m.span.end = start + m.length;
                    start = m.span.end
                }
                Events::Poly(p) => {
                    p.length *= step_size;
                    p.span.start = start;
                    p.span.end = start + p.length;
                    start = p.span.end
                }
            }
        }
    }

    fn filter_mut<F>(&mut self, predicate: &mut F) -> bool
    where
        F: FnMut(&mut Event) -> bool,
    {
        match self {
            Events::Multi(m) => {
                m.events.retain_mut(|e| e.filter_mut(predicate));
                !m.events.is_empty()
            }
            Events::Poly(p) => {
                p.channels.retain_mut(|e| e.filter_mut(predicate));
                !p.channels.is_empty()
            }
            Events::Single(e) => predicate(e),
        }
    }

    fn crop_drop(&mut self, span: &Span, overlap: bool) -> bool {
        let s = self.span_mut();
        let keep = if overlap {
            span.overlaps(s)
        } else {
            span.includes(s)
        };

        if keep {
            s.crop(span);
            // self.set_length(length);
        }
        keep && s.length() > Fraction::ZERO
    }

    fn crop(&mut self, span: &Span, overlap: bool) -> bool {
        match self {
            Events::Single(_) => self.crop_drop(span, overlap),
            Events::Multi(m) => {
                m.events.retain_mut(|e| e.crop(span, overlap));
                let empty = m.events.is_empty();
                self.crop_drop(span, overlap) && !empty
            }
            Events::Poly(p) => {
                p.channels.retain_mut(|e| e.crop(span, overlap));
                let empty = p.channels.is_empty();
                self.crop_drop(span, overlap) && !empty
            }
        }
    }

    fn cropped(mut self, span: &Span, overlap: bool) -> Self {
        self.crop(span, overlap);
        self
    }

    fn mutate_events<F>(&mut self, fun: &mut F)
    where
        F: FnMut(&mut Event),
    {
        match self {
            Events::Single(s) => {
                fun(s);
            }
            Events::Multi(m) => {
                for e in &mut m.events {
                    e.mutate_events(fun);
                }
            }
            Events::Poly(p) => {
                for e in &mut p.channels {
                    e.mutate_events(fun);
                }
            }
        }
    }

    /// recursively transform the spans of events from 0..1 to a given span
    fn transform_spans(&mut self, span: &Span) {
        let unit = span.length();
        match self {
            Events::Single(s) => {
                s.length *= unit;
                s.span.transform(span);
            }
            Events::Multi(m) => {
                m.length *= unit;
                m.span.transform(span);
                for e in &mut m.events {
                    e.transform_spans(&m.span);
                }
            }
            Events::Poly(p) => {
                p.length *= unit;
                p.span.transform(span);
                for e in &mut p.channels {
                    e.transform_spans(&p.span);
                }
            }
        }
    }
    fn transformed(mut self, span: &Span) -> Self {
        self.transform_spans(span);
        self
    }

    /// recursively transform the spans of events to 0..1 range
    fn normalize_spans(&mut self, span: &Span) {
        match self {
            Events::Single(s) => {
                s.span.normalize(span);
                s.length = s.span.length();
            }
            Events::Multi(m) => {
                for e in &mut m.events {
                    e.normalize_spans(&m.span);
                }
                m.span.normalize(span);
                m.length = m.span.length();
            }
            Events::Poly(p) => {
                for e in &mut p.channels {
                    e.normalize_spans(&p.span);
                }
                p.span.normalize(span);
                p.length = p.span.length();
            }
        }
    }

    fn normalized(mut self, span: &Span) -> Self {
        self.normalize_spans(span);
        self
    }

    fn into_flat_channels(self) -> Vec<Vec<Event>> {
        let mut channels = vec![vec![]];
        self.flatten(&mut channels, 0);
        channels.retain(|c| !c.is_empty());
        Self::merge(&mut channels);
        channels
    }

    /// Recursively collapses Multi and Poly Events into vectors of Single Events,
    /// returning the number of extra channels used next to the given one
    fn flatten(self, channels: &mut Vec<Vec<Event>>, channel: usize) -> usize {
        match self {
            Events::Single(s) => {
                channels[channel].push(s);
                0
            }
            Events::Multi(m) => m
                .events
                .into_iter()
                .map(|e| e.flatten(channels, channel))
                .max()
                .unwrap_or_default(),
            Events::Poly(p) => {
                let extra_channels = p.channels.len().saturating_sub(1);
                p.channels
                    .into_iter()
                    .enumerate()
                    .fold(0, |a, (i, e)| {
                        let target = channel + a + i;
                        if channels.len() == target {
                            channels.push(vec![])
                        }
                        a + e.flatten(channels, target)
                    })
                    .saturating_add(extra_channels)
            }
        }
    }

    // filter out holds while extending preceding events
    fn merge_holds(events: &mut Vec<Event>) {
        if events.iter().any(|e| e.value == Constant::Hold) {
            let mut result: Vec<Event> = Vec::with_capacity(events.len());
            for e in events.iter() {
                match e.value {
                    Constant::Hold => {
                        if let Some(last) = result.last_mut() {
                            last.extend(e)
                        }
                    }
                    _ => result.push(e.clone()),
                }
            }
            *events = result
        }
    }

    /// Removes Holds in all channels by extending preceding events
    fn merge(channels: &mut [Vec<Event>]) {
        for events in channels.iter_mut() {
            Self::merge_holds(events);
        }
    }

    fn reverse(&mut self, outer: &Span) {
        match self {
            Events::Single(Event { span, .. }) => {
                span.reverse(outer);
            }
            Events::Multi(MultiEvents { span, events, .. }) => {
                for e in events.iter_mut() {
                    e.reverse(outer);
                }
                // span.reverse(outer);
                events.reverse();
            }
            Events::Poly(PolyEvents { span, channels, .. }) => {
                for e in channels.iter_mut() {
                    e.reverse(outer);
                }
                // span.reverse(outer);
            }
        }
    }
    fn reversed(mut self, span: Option<Span>) -> Self {
        if let Some(span) = span {
            self.reverse(&span)
        }
        self
    }

    fn log(self, s: &str) -> Self {
        println!("\n{s}");
        self.print(0, (0, 0));
        self
    }

    fn print(&self, depth: usize, (i, c): (usize, usize)) {
        match self {
            Events::Single(event) => {
                println!(" {}│{:02}│ {:?}", "    ".repeat(depth), i, event);
            }
            Events::Multi(m) => {
                println!(" {}[{}] {}", "    ".repeat(depth), m.events.len(), m.span);

                for (i, e) in m.events.iter().enumerate() {
                    e.print(depth + 1, (i, c));
                }
            }
            Events::Poly(p) => {
                println!(" {}/{}/ {}", "--".repeat(depth), p.channels.len(), p.span);
                for (ci, e) in p.channels.iter().enumerate() {
                    e.print(depth + 1, (i, c + ci));
                }
            }
        }
    }
}

// -------------------------------------------------------------------------------------------------

#[derive(Parser)]
#[grammar = "tidal/cycle.pest"]
struct CycleParser {}

impl CycleParser {
    fn parse_from_rule(rule: Rule, input: &'_ str) -> Result<Pair<'_, Rule>, String> {
        match Self::parse(rule, input) {
            Ok(mut tree) => {
                if let Some(step_pair) = tree.next() {
                    #[cfg(test)]
                    {
                        println!("\nTREE");
                        Self::print_pairs(&step_pair, 0);
                    }
                    Ok(step_pair)
                } else {
                    Err("couldn't parse input".to_string())
                }
            }
            Err(err) => Err(format!("{}", err)),
        }
    }

    #[cfg(test)]
    fn print_pairs(pair: &Pair<Rule>, level: usize) {
        println!(
            "{} {:?} {:?}",
            indent_lines(level),
            pair.as_rule(),
            pair.as_str()
        );
        for p in pair.clone().into_inner() {
            Self::print_pairs(&p, level + 1)
        }
    }

    /// the errors here should be unreachable unless there is a bug in the pest grammar
    /// recursively parse a pair as a Step
    fn step(pair: Pair<Rule>) -> Result<Step, String> {
        match pair.as_rule() {
            Rule::variable => Self::variable(pair),
            Rule::single => Ok(Self::single(pair)?),
            Rule::repeat => Ok(Step::Repeat),
            Rule::subdivision | Rule::mini => Self::group(pair, Step::subdivision),
            Rule::alternating => Self::group(pair, Step::alternating),
            Rule::polymeter => Self::polymeter(pair),
            Rule::range => Self::range(pair),
            Rule::expression => Self::expression(pair),
            _ => Err(format!(
                "unexpected rule, this is a bug in the parser\n{:?}",
                pair
            )),
        }
    }

    fn variable(pair: Pair<Rule>) -> Result<Step, String> {
        pair.into_inner()
            .next()
            .ok_or_else(|| "error in grammar, missing variable name".to_string())
            .map(|name_pair| Rc::from(name_pair.as_str()))
            .map(Step::Var)
    }

    fn variable_target(
        pair: Pair<Rule>,
        target_name: &str,
        kind: TargetKind,
    ) -> Result<Step, String> {
        let name = Rc::from(target_name);
        pair.clone()
            .into_inner()
            .next()
            .map(|variable_pair| {
                Ok(Step::Targeted(Targeted {
                    step: Box::new(Step::Single(Single {
                        value: Constant::Null,
                        string: Rc::clone(&name),
                    })),
                    kind: Some(kind),
                    target: Box::new(Self::variable(variable_pair)?),
                }))
            })
            .ok_or_else(|| format!("error in grammar, unexpected rule for variable\n{pair:?}"))?
    }

    /// parse a pair inside a single as a value
    fn single(pair: Pair<Rule>) -> Result<Step, String> {
        let pair = pair
            .clone()
            .into_inner()
            .next()
            .ok_or_else(|| format!("empty single {}", pair))?;

        let string = Rc::from(pair.as_str());

        let constant =
            match pair.as_rule() {
                // Rule::variable => Self::variable(pair),
                Rule::target => {
                    let name = pair.as_str().get(0..1).ok_or_else(|| {
                        format!("error in grammar, missing target key in pair\n{:?}", pair)
                    })?;
                    let value = pair.clone().into_inner().next().ok_or_else(|| {
                        format!("error in grammar, missing target value in pair\n{:?}", pair)
                    })?;

                    match name.as_bytes() {
                        b"#" => match value.as_rule() {
                            Rule::integer => Constant::Target(Target::Index(
                                Constant::parse_integer(value.as_str())?,
                            )),
                            Rule::variable => {
                                return Self::variable_target(pair, name, TargetKind::Index);
                            }
                            _ => {
                                return Err("error in grammar, unexpected rule for target index"
                                    .to_string());
                            }
                        },
                        _ => match value.as_rule() {
                            Rule::float => Constant::Target(Target::NamedFloat(
                                Rc::from(name),
                                Constant::parse_float(value.as_str())?,
                            )),
                            Rule::variable => {
                                return Self::variable_target(
                                    pair,
                                    name,
                                    TargetKind::Named(Rc::from(name)),
                                );
                            }
                            _ => {
                                return Err("error in grammar, unexpected rule for target float"
                                    .to_string());
                            }
                        },
                    }
                }
                _ => match pair.as_rule() {
                    Rule::integer => Constant::from_integer(pair.as_str())?,
                    Rule::float => Constant::from_float(pair.as_str())?,
                    Rule::number => {
                        if let Some(n) = pair.into_inner().next() {
                            match n.as_rule() {
                                Rule::integer => Constant::from_integer(n.as_str())?,
                                Rule::float => Constant::from_float(n.as_str())?,
                                _ => return Err(format!("unrecognized number\n{:?}", n)),
                            }
                        } else {
                            return Err("empty single".to_string());
                        }
                    }
                    Rule::hold => Constant::Hold,
                    Rule::rest => Constant::Rest,
                    Rule::pitch => Constant::Pitch(Pitch::parse(pair)),
                    Rule::chord => {
                        let mut pitch = Pitch { note: 0, octave: 4 };
                        let mut mode = "";
                        for p in pair.into_inner() {
                            match p.as_rule() {
                                Rule::pitch => {
                                    pitch = Pitch::parse(p);
                                }
                                Rule::mode => {
                                    mode = p.as_str();
                                }
                                _ => (),
                            }
                        }
                        Constant::Chord(pitch, Rc::from(mode))
                    }
                    Rule::name => Constant::Name(Rc::from(pair.as_str())),
                    _ => return Err(format!("unrecognized target value\n{:?}", pair)),
                },
            };

        Ok(Step::Single(Single {
            value: constant,
            string,
        }))
    }

    /// helper to split a list of pairs over a rule, used for stacks and split shorthand
    fn split_over(pairs: Vec<Pair<Rule>>, rule: Rule) -> Vec<Vec<Pair<Rule>>> {
        pairs.into_iter().fold(vec![vec![]], |mut a, p| {
            if p.as_rule() == rule {
                a.push(vec![])
            } else {
                a.last_mut()
                    .expect("we start the fold with one vec inside")
                    .push(p)
            }
            a
        })
    }

    fn with_choices(pairs: Vec<Pair<Rule>>) -> Result<Vec<Step>, String> {
        let mut choiced_pairs: Vec<Vec<Pair<Rule>>> = vec![];

        let mut is_choice = false;
        for p in pairs.into_iter().filter(|p| p.as_rule() != Rule::EOI) {
            if p.as_rule() == Rule::choice_op {
                is_choice = true;
            } else if is_choice {
                let last = choiced_pairs
                    .last_mut()
                    .ok_or("this can never happen as '|' can never start a section")?;
                last.push(p);
                is_choice = false
            } else {
                choiced_pairs.push(vec![p])
            }
        }

        choiced_pairs
            .into_iter()
            .map(|vs| {
                if let Some(first) = vs.first() {
                    if vs.len() > 1 {
                        Ok(Step::Choices(Choices {
                            choices: Self::with_choices(vs)?,
                        }))
                    } else {
                        Self::step(first.clone())
                    }
                } else {
                    Ok(Step::rest())
                }
            })
            .collect()
    }

    fn section(pairs: Vec<Pair<Rule>>) -> Result<Vec<Step>, String> {
        let split_pairs = Self::split_over(pairs, Rule::split_op)
            .into_iter()
            .map(Self::with_choices)
            .collect::<Result<Vec<Vec<Step>>, String>>()?;

        Ok(if split_pairs.len() > 1 {
            split_pairs.into_iter().map(Step::subdivision).collect()
        } else {
            split_pairs.first().unwrap_or(&vec![]).to_owned()
        })
    }

    fn stacks(pairs: Vec<Pair<Rule>>) -> Result<Vec<Vec<Step>>, String> {
        let mut stacks = Self::split_over(pairs, Rule::stack_op)
            .into_iter()
            .map(Self::section)
            .collect::<Result<Vec<Vec<Step>>, String>>()?;
        stacks.retain(|s| !s.is_empty());
        Ok(stacks)
    }

    fn group(pair: Pair<Rule>, fun: fn(Vec<Step>) -> Step) -> Result<Step, String> {
        let stacks = Self::stacks(pair.into_inner().collect())?;

        match stacks.len() {
            0 => Ok(Step::rest()),
            1 => {
                let steps = stacks.first().unwrap();
                if steps.is_empty() {
                    Ok(Step::rest())
                } else {
                    Ok(fun(steps.to_owned()))
                }
            }
            _ => Ok(Step::Stack(Stack {
                stack: stacks.into_iter().map(fun).collect(),
            })),
        }
    }

    fn polymeter_tail(pair: Pair<Rule>) -> Result<Step, String> {
        if let Some(count) = pair.clone().into_inner().next() {
            Self::step(count)
        } else {
            Err(format!(
                "error in grammar, missing polymeter count '{}'",
                pair.as_str()
            ))
        }
    }

    fn polymeter(pair: Pair<Rule>) -> Result<Step, String> {
        let (stacked_pairs, count_pairs): (Vec<Pair<Rule>>, Vec<Pair<Rule>>) = pair
            .into_inner()
            .partition(|p| p.as_rule() != Rule::polymeter_tail);

        let count: Option<Step> = if let Some(pair) = count_pairs.first() {
            Some(Self::polymeter_tail(pair.to_owned())?)
        } else {
            None
        };

        let stacks = Self::stacks(stacked_pairs)?;

        let (stack, steps): (Option<Vec<Vec<Step>>>, Option<Vec<Step>>) =
            if let Some(first) = stacks.first() {
                if stacks.len() > 1 {
                    (Some(stacks), None)
                } else {
                    (None, Some(first.to_owned()))
                }
            } else {
                (None, None)
            };

        match (count, stack, steps) {
            // empty polymeters become a single rest
            // {}, {}%2 ...
            (_, None, None) => Ok(Step::rest()),
            // if there is only one section and no count, it is treated as a subdivision
            (None, None, Some(steps)) => Ok(Step::subdivision(steps)),
            // a mono polymeter with optional count
            (count, None, Some(steps)) => Ok(Step::polymeter(vec![steps], count)),
            // a stacked polymeter with optional count
            (count, Some(stack), _) => Ok(Step::polymeter(stack, count)),
        }
    }

    fn integer_or_variable(pair: Pair<Rule>) -> Result<Step, String> {
        match pair.as_rule() {
            Rule::integer => Ok(Step::constant(
                Constant::Integer(pair.as_str().parse::<i32>().map_err(|_| {
                    format!(
                        "error in grammar, integer cannot be parsed '{}'",
                        pair.as_str()
                    )
                })?),
                Some(pair.as_str()),
            )),
            Rule::variable => Self::variable(pair),
            _ => Err("error in grammar".to_string()),
        }
    }

    fn range(pair: Pair<Rule>) -> Result<Step, String> {
        let mut inner = pair.clone().into_inner();

        let start_pair = inner
            .next()
            .ok_or_else(|| format!("error in grammar, empty range expression\n{:?}", pair))?;

        let end_pair = inner
            .next()
            .ok_or("error in grammar, incomplete range expression")?;

        Ok(Step::Ranged(Ranged {
            start: Box::new(Self::integer_or_variable(start_pair)?),
            end: Box::new(Self::integer_or_variable(end_pair)?),
        }))
    }

    fn bjorklund(left: Step, op_pair: Pair<Rule>) -> Result<Step, String> {
        let mut inner = op_pair.clone().into_inner();

        let steps = inner
            .next()
            .ok_or_else(|| format!("no steps in bjorklund\n{:?}", op_pair))
            .and_then(Self::step)?;

        let pulses = inner
            .next()
            .ok_or_else(|| format!("no pulse in bjorklund\n{:?}", op_pair))
            .and_then(Self::step)?;

        let rotate = inner.next().map(Self::step).transpose()?;

        Ok(Step::Bjorklund(Bjorklund {
            left: Box::new(left),
            pulses: Box::new(pulses),
            steps: Box::new(steps),
            rotation: rotate.map(Box::new),
        }))
    }

    fn invalid_right_hand() -> String {
        String::from("unreachable: missing right hand side from op_pair, error in grammar!")
    }

    fn optional_single_right_hand(
        op_pair: Pair<Rule>,
        default: fn() -> Step,
    ) -> Result<Step, String> {
        if let Some(pair) = op_pair.into_inner().next() {
            match pair.as_rule() {
                Rule::single => Self::single(pair),
                Rule::variable => Self::variable(pair),
                _ => Err("error in grammar".to_string()),
            }
        } else {
            Ok(default())
        }
    }

    // TODO allow for a pattern on the right for weight and replicate
    // with the current pest setup, this seems impossible if we want to support optional parameter here
    // at least it is impossible without major rearrangement of the grammar and parsing
    fn weight_expression(left: Step, op_pair: Pair<Rule>) -> Result<Step, String> {
        let weight = Self::optional_single_right_hand(op_pair, || {
            Step::constant(Constant::Float(2.0), Some("2.0"))
        })?;

        Ok(Step::Weighted(Weighted {
            step: Box::new(left),
            weight: Box::new(weight),
        }))
    }

    fn replicate_expression(left: Step, op_pair: Pair<Rule>) -> Result<Step, String> {
        let count = Self::optional_single_right_hand(op_pair, || {
            Step::constant(Constant::Float(2.0), Some("2.0"))
        })?;

        Ok(Step::Replicated(Replicated {
            step: Box::new(left),
            repeats: Box::new(count),
        }))
    }

    fn degrade_expression(step: Step, op_pair: Pair<Rule>) -> Result<Step, String> {
        let chance = Self::optional_single_right_hand(op_pair, || {
            Step::constant(Constant::Float(0.5), Some("0.5"))
        })?;

        Ok(Step::Degrade(Degraded {
            step: Box::new(step),
            chance: Box::new(chance),
        }))
    }

    fn speed_expression(left: Step, op: SpeedOp, op_pair: Pair<Rule>) -> Result<Step, String> {
        let right = op_pair
            .into_inner()
            .next()
            .ok_or_else(Self::invalid_right_hand)
            .and_then(Self::step)?;
        Ok(Step::SpeedExpression(SpeedExpression {
            step: Box::new(left),
            mult: Box::new(right),
            op,
        }))
    }

    fn target_expression(left: Step, op_pair: Pair<Rule>) -> Result<Step, String> {
        let right = op_pair
            .into_inner()
            .next()
            .ok_or_else(Self::invalid_right_hand)?;

        let (kind, target) = match right.as_rule() {
            Rule::target_assign => {
                let mut right = right.into_inner();

                let target_name_pair =
                    right.next().ok_or("error in grammar, missing target key")?;
                if target_name_pair.as_rule() != Rule::target_name {
                    return Err("error in grammar, expected target_name".to_string());
                }

                let p = right.next().ok_or("missing step pattern")?;
                let mut target_name = target_name_pair.into_inner();
                if let Some(target_name) = target_name.next() {
                    // target name was specified
                    (Some(TargetKind::Named(Rc::from(target_name.as_str()))), p)
                } else {
                    // # was used as indexed target
                    (Some(TargetKind::Index), p)
                }
            }
            _ => (None, right),
        };

        Ok(Step::Targeted(Targeted {
            step: Box::new(left),
            kind,
            target: Box::new(Self::step(target)?),
        }))
    }

    fn expression(pair: Pair<Rule>) -> Result<Step, String> {
        let mut inner = pair.clone().into_inner();
        // Initialize 'left' with the first step (single or group).
        let mut left = Self::step(
            inner
                .next()
                .ok_or_else(|| format!("empty expression\n{:?}", pair))?,
        )?;
        // Loop over operators and parameters, creating a nested expression if multiple pairs are present
        for op_pair in inner {
            left = match Operator::parse(op_pair.clone())? {
                Operator::Replicate() => Self::replicate_expression(left, op_pair)?,
                Operator::Weight() => Self::weight_expression(left, op_pair)?,
                Operator::Speed(op) => Self::speed_expression(left, op, op_pair)?,
                Operator::Target() => Self::target_expression(left, op_pair)?,
                Operator::Degrade() => Self::degrade_expression(left, op_pair)?,
                Operator::Bjorklund() => Self::bjorklund(left, op_pair)?,
            }
        }
        Ok(left)
    }
}

// -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct CycleState {
    iteration: u32,
    rng: Xoshiro256PlusPlus,
    events: usize,
}

impl Cycle {
    fn sub_length(
        step: &Step,
        state: &mut CycleState,
        cycle: u32,
        limit: usize,
        overlap: bool,
        vars: Option<&Vars>,
    ) -> Result<Fraction, String> {
        match step {
            Step::Subdivision(sub) => sub
                .steps
                .iter()
                .try_fold((Fraction::ZERO, Fraction::ZERO), |(length, last), step| {
                    let last = match step {
                        Step::Repeat => last,
                        s => match s {
                            Step::Replicated(r) => Some(r.repeats.as_ref()),
                            Step::Weighted(w) => Some(w.weight.as_ref()),
                            _ => None,
                        }
                        .map(|step| {
                            Self::output(step, state, cycle, limit, overlap, vars)
                                .map(|out| out.first().and_then(|e| e.value.to_fraction()))
                        })
                        .transpose()?
                        .flatten()
                        .unwrap_or(Fraction::ONE),
                    };
                    Ok((length + last, last))
                })
                .map(|t| t.0),
            _ => Ok(Fraction::ONE),
        }
    }

    // helper to calculate the right multiplier for polymeter and speed expressions
    fn step_multiplier(op: &SpeedOp, value: &Constant) -> Fraction {
        match op {
            SpeedOp::Fast() => value.to_fraction(),
            SpeedOp::Slow() => value.to_float().and_then(|div| {
                (!div.is_zero())
                    .then_some(Fraction::from_f64(1.0 / div))
                    .flatten()
            }),
            SpeedOp::Fit(outer) => value
                .to_fraction()
                .and_then(|inner| (!outer.is_zero()).then_some(inner / outer)),
        }
        .unwrap_or(Fraction::ZERO)
    }

    // overlay two lists of events and apply the targets from the second to the first
    fn apply_targets(events: &mut [Event], target_events: &[Event], kind: Option<&TargetKind>) {
        for target_event in target_events.iter() {
            if let Some(target) = target_event.value.to_target(&target_event.string, kind) {
                for event in events.iter_mut() {
                    if event.span.overlaps(&target_event.span)
                        && !{
                            let this = &event;
                            let target: &Target = &target;
                            this.targets.iter().any(|t| t.equal_key(target))
                        }
                    {
                        event.targets.push(target.clone());
                    }
                }
            }
            // add all targets of the target value too, if there are any
            if !target_event.targets.is_empty() {
                for event in events.iter_mut() {
                    if event.span.overlaps(&target_event.span) {
                        for target in &target_event.targets {
                            if !{
                                let this = &event;
                                this.targets.iter().any(|t| t.equal_key(target))
                            } {
                                event.targets.push(target.clone());
                            }
                        }
                    }
                }
            }
        }
    }

    // helper to output a Step as channels of flat event lists
    fn output_flat(
        step: &Step,
        state: &mut CycleState,
        cycle: u32,
        limit: usize,
        vars: Option<&Vars>,
    ) -> Result<(Vec<Vec<Event>>, Span), String> {
        let mut events = Self::output(step, state, cycle, limit, true, vars)?;
        events.transform_spans(&events.get_span());
        let span = events.get_span();
        Ok((events.into_flat_channels(), span))
    }

    // generate events from Target expressions
    fn output_with_target(
        exp: &Targeted,
        state: &mut CycleState,
        cycle: u32,
        limit: usize,
        overlap: bool,
        vars: Option<&Vars>,
    ) -> Result<Events, String> {
        let (step, target_kind, target_step) =
            (exp.step.as_ref(), exp.kind.as_ref(), exp.target.as_ref());

        match target_step {
            // assign single value to avoid generating events
            Step::Single(single) => {
                let mut events = Self::output(step, state, cycle, limit, overlap, vars)?;
                if let Some(target) = single.value.to_target(&single.string, target_kind) {
                    events.mutate_events(&mut |event: &mut Event| {
                        if !{
                            let this = &event;
                            let target: &Target = &target;
                            this.targets.iter().any(|t| t.equal_key(target))
                        } {
                            event.targets.push(target.clone());
                        }
                    });
                }
                Ok(events)
            }
            _ => {
                // generate all the events as flat vecs from both the left and right side of the expression
                let (left_channels, left_span) =
                    Self::output_flat(step, state, cycle, limit, vars)?;
                let (target_channels, _) =
                    Self::output_flat(target_step, state, cycle, limit, vars)?;

                // iterate over channels from both sides to create necessary new stacks if the right side is polyphonic
                let mut channel_events: Vec<Events> = Vec::with_capacity(target_channels.len());
                for channel in target_channels.into_iter() {
                    for left_channel in left_channels.iter() {
                        let mut cloned_left = left_channel.clone();
                        Self::apply_targets(&mut cloned_left, &channel, target_kind);
                        channel_events.push(Events::multi(
                            cloned_left.into_iter().map(Events::Single).collect(),
                            left_span.length(),
                            left_span,
                        ));
                    }
                }
                // put all the resulting events back together
                Ok(Events::poly(channel_events, left_span.length(), left_span))
            }
        }
    }

    fn scaled_span(cycle: u32, mult: Fraction) -> Result<Span, String> {
        let a = Fraction::from_u32(cycle).ok_or(OVERFLOW_ERROR)? * mult;
        let b = a + mult;
        Ok(Span::new(a, b))
    }

    fn output_span(
        step: &Step,
        state: &mut CycleState,
        span: &Span,
        limit: usize,
        overlap: bool,
        vars: Option<&Vars>,
    ) -> Result<Events, String> {
        Ok(Events::Multi(MultiEvents {
            span: *span,
            length: span.length(),
            events: span
                .whole_range()
                .map(|cycle| {
                    let span = Span::new(
                        Fraction::from_u32(cycle).ok_or(OVERFLOW_ERROR)?,
                        Fraction::from_u32(cycle + 1).ok_or(OVERFLOW_ERROR)?,
                    );

                    Ok(Self::output(step, state, cycle, limit, overlap, vars)?.transformed(&span))
                })
                .collect::<Result<Vec<Events>, String>>()?,
        })
        .cropped(span, true))
    }

    // output a multiplied pattern expression with support for patterns on the right side
    #[allow(clippy::too_many_arguments)]
    fn output_with_speed(
        step: &Step,
        op: &SpeedOp,
        mult: &Step,
        state: &mut CycleState,
        cycle: u32,
        limit: usize,
        overlap: bool,
        vars: Option<&Vars>,
    ) -> Result<Events, String> {
        match mult {
            // multiply with single values to avoid generating events
            Step::Single(single) => {
                // apply multiplier
                let mult = Self::step_multiplier(op, &single.value);
                let span = Self::scaled_span(cycle, mult)?;
                Ok(Self::output_span(step, state, &span, limit, overlap, vars)?
                    .normalized(&span)
                    .reversed(mult.is_negative().then_some(Span::default())))
            }
            _ => {
                // output mult events from the right-side step
                let channels = Self::output(mult, state, cycle, limit, overlap, vars)?
                    .transformed(&Span::default())
                    .into_flat_channels()
                    .into_iter()
                    .map(|channel| {
                        let events = channel
                            .into_iter()
                            .map(|event| {
                                // output the left-side with each mult a crop it
                                // by the right event's span
                                let mult = Self::step_multiplier(op, &event.value);
                                let span = Self::scaled_span(cycle, mult.abs())?;
                                let crop_window = &event.span.transformed(&span);
                                Ok(Self::output_span(step, state, &span, limit, overlap, vars)?
                                    .cropped(crop_window, true)
                                    .reversed(mult.is_negative().then_some(*crop_window))
                                    .normalized(&span))
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        Ok(Events::multi(events, Fraction::ONE, Span::default()))
                    })
                    .collect::<Result<Vec<Events>, String>>()?;

                // put all the resulting events back together
                Ok(Events::poly(channels, Fraction::ONE, Span::default()))
            }
        }
    }

    // recursively output events for the entire cycle based on some state (random seed)
    fn output(
        step: &Step,
        state: &mut CycleState,
        cycle: u32,
        limit: usize,
        overlap: bool,
        vars: Option<&Vars>,
    ) -> Result<Events, String> {
        let events = match step {
            Step::Var(name) => vars
                .and_then(|vars| {
                    vars.get(name)
                        .map(|step| Self::output(step, state, cycle, limit, overlap, Some(vars)))
                })
                .unwrap_or(Ok(Events::named(name)))?,
            Step::Single(s) => {
                state.events += 1;
                if state.events > limit {
                    return Err(format!(
                        "the cycle's event limit of {} was exceeded!",
                        limit
                    ));
                }
                Events::Single(Event {
                    length: Fraction::ONE,
                    span: Span::default(),
                    string: Rc::clone(&s.string),
                    value: s.value.clone(),
                    targets: vec![],
                })
            }
            Step::Subdivision(sd) => {
                if sd.steps.is_empty() {
                    Events::empty()
                } else {
                    let mut events = sd.steps.iter().try_fold(
                        vec![],
                        |mut ls: Vec<Events>, s| -> Result<Vec<Events>, String> {
                            ls.push(match (s, ls.last()) {
                                (Step::Repeat, last) => last.cloned().unwrap_or(Events::empty()),
                                _ => Self::output(s, state, cycle, limit, overlap, vars)?,
                            });
                            Ok(ls)
                        },
                    )?;

                    Events::subdivide_lengths(&mut events);
                    Events::multi(events, Fraction::ONE, Span::default())
                }
            }
            Step::Weighted(we) => {
                let weight = Self::output(we.weight.as_ref(), state, cycle, limit, overlap, vars)?
                    .first()
                    .and_then(|e| e.value.to_fraction())
                    .unwrap_or(Fraction::ONE);

                Self::output(we.step.as_ref(), state, cycle, limit, overlap, vars)?
                    .with_length(weight)
            }
            Step::Replicated(we) => {
                let repeats =
                    Self::output(we.repeats.as_ref(), state, cycle, limit, overlap, vars)?
                        .first()
                        .and_then(|e| e.value.to_float())
                        .unwrap_or(2.0);

                let ceil = repeats.ceil();
                let len = if ceil == 0.0 { 1 } else { ceil as usize };
                let mult = repeats / ceil;

                let steps = vec![we.step.as_ref().clone(); len];
                let sub = Step::subdivision(steps);

                // PERF cache this if the right side is static
                let step = Step::SpeedExpression(SpeedExpression {
                    op: SpeedOp::Fast(),
                    step: Box::from(sub),
                    mult: Box::from(Step::Single(Single {
                        value: Constant::Float(mult),
                        string: Rc::from(""),
                    })),
                });

                Self::output(&step, state, cycle, limit, overlap, vars)?
                    .with_length(Fraction::from_f64(repeats).unwrap_or(Fraction::ONE))
            }
            Step::Choices(cs) => {
                let choice = state.rng.random_range(0..cs.choices.len());
                Self::output(&cs.choices[choice], state, cycle, limit, overlap, vars)?
            }
            Step::Polymeter(pm) => {
                if let Some(count) = &pm.count {
                    Events::poly(
                        pm.stack
                            .iter()
                            .map(|sub| {
                                let op = &SpeedOp::Fit(Self::sub_length(
                                    sub, state, cycle, limit, overlap, vars,
                                )?);
                                Self::output_with_speed(
                                    sub, op, count, state, cycle, limit, overlap, vars,
                                )
                            })
                            .collect::<Result<_, _>>()?,
                        Fraction::ONE,
                        Span::default(),
                    )
                } else {
                    let Some(first) = pm.stack.first() else {
                        return Ok(Events::empty());
                    };

                    let first_length = Self::sub_length(first, state, cycle, limit, overlap, vars)?;
                    let mult = Step::constant(
                        Constant::Float((first_length).to_f64().unwrap_or_default()),
                        None,
                    );

                    Events::poly(
                        pm.stack
                            .iter()
                            .enumerate()
                            .map(|(i, sub)| {
                                let op = &SpeedOp::Fit(if i == 0 {
                                    first_length
                                } else {
                                    Self::sub_length(sub, state, cycle, limit, overlap, vars)?
                                });
                                Self::output_with_speed(
                                    sub, op, &mult, state, cycle, limit, overlap, vars,
                                )
                            })
                            .collect::<Result<_, _>>()?,
                        Fraction::ONE,
                        Span::default(),
                    )
                }
            }
            Step::Stack(st) => Events::poly(
                st.stack
                    .iter()
                    .map(|s| Self::output(s, state, cycle, limit, overlap, vars))
                    .collect::<Result<_, _>>()?,
                Fraction::ONE,
                Span::default(),
            ),
            Step::Degrade(d) => {
                let chance = Self::output(d.chance.as_ref(), state, cycle, limit, overlap, vars)?
                    .first()
                    .and_then(|e| e.value.to_chance());

                let mut out = Self::output(d.step.as_ref(), state, cycle, limit, overlap, vars)?;
                out.mutate_events(&mut |event: &mut Event| {
                    if let Some(chance) = chance {
                        if chance < state.rng.random_range(0.0..1.0) {
                            event.value = Constant::Rest;
                            event.string = Rc::from("~");
                        }
                    }
                });
                out
            }
            Step::Targeted(e) => Self::output_with_target(e, state, cycle, limit, overlap, vars)?,
            Step::SpeedExpression(e) => Self::output_with_speed(
                &e.step, &e.op, &e.mult, state, cycle, limit, overlap, vars,
            )?,
            Step::Bjorklund(b) => {
                let mut events = vec![];

                let steps = Self::output(&b.steps, state, cycle, limit, overlap, vars)?
                    .first()
                    .and_then(|e| e.value.to_integer())
                    .unwrap_or(0);
                let pulses = Self::output(&b.pulses, state, cycle, limit, overlap, vars)?
                    .first()
                    .and_then(|e| e.value.to_integer())
                    .unwrap_or(0);
                let rotation = {
                    if let Some(r) = &b.rotation {
                        Self::output(r, state, cycle, limit, overlap, vars)?
                            .first()
                            .and_then(|e| e.value.to_integer())
                            .unwrap_or(0)
                    } else {
                        0
                    }
                };

                // TODO support something other than Step::Single as the right hand side
                events.reserve(pulses as usize);
                let out = Self::output(&b.left, state, cycle, limit, overlap, vars)?;
                for pulse in euclidean(steps.max(0) as u32, pulses.max(0) as u32, rotation) {
                    if pulse {
                        events.push(out.clone())
                    } else {
                        events.push(Events::empty())
                    }
                }

                Events::subdivide_lengths(&mut events);
                Events::multi(events, Fraction::ONE, Span::default())
            }

            Step::Ranged(r) => {
                let start = Self::output(r.start.as_ref(), state, cycle, limit, overlap, vars)?
                    .first()
                    .and_then(|e| e.value.to_integer())
                    .unwrap_or(0);
                let end = Self::output(r.end.as_ref(), state, cycle, limit, overlap, vars)?
                    .first()
                    .and_then(|e| e.value.to_integer())
                    .unwrap_or(0);

                let length = (start - end).abs();
                let range = if start <= end {
                    Box::new(start..=end) as Box<dyn Iterator<Item = i32>>
                } else {
                    Box::new((end..=start).rev()) as Box<dyn Iterator<Item = i32>>
                };

                // PERF cache this if the range is static
                let step = Step::Weighted(Weighted {
                    weight: Box::new(Step::constant(Constant::Integer(length), None)),
                    step: Box::new(Step::Subdivision(Subdivision {
                        steps: {
                            let mut steps = vec![];
                            for i in range {
                                steps.push(Step::Single(Single {
                                    value: Constant::Integer(i),
                                    string: Rc::from(i.to_string()),
                                }))
                            }
                            steps
                        },
                    })),
                });

                Self::output(&step, state, cycle, limit, overlap, vars)?
            }
            Step::Repeat => Events::empty(),
        };
        Ok(events)
    }

    #[cfg(test)]
    fn print_steps(step: &Step, level: usize) {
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

    #[cfg(test)]
    fn print(&self) {
        Self::print_steps(&self.root, 0);
    }
}

// -------------------------------------------------------------------------------------------------

#[cfg(test)]
fn indent_lines(level: usize) -> String {
    let mut lines = String::new();
    for i in 0..level {
        lines += [" │", " |"][i % 2];
    }
    lines
}

#[cfg(test)]
mod tests;
