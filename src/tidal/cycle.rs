use rand::{Rng, SeedableRng, rng};
use rand_xoshiro::Xoshiro256PlusPlus;
use std::fmt::Debug;
use std::fmt::Display;
use std::{collections::HashMap, rc::Rc};

type Fraction = num_rational::Rational32;
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};

use crate::{
    rhythm::euclidean::euclidean,
    tidal::{
        parse::{Parse, Rule},
        step::{
            Constant, Single, SpeedExpression, SpeedOp, Step, Subdivision, Target, TargetKind,
            Targeted, Weighted,
        },
    },
};

type Vars = HashMap<Rc<str>, Step>;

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

impl Cycle {
    const OVERFLOW_ERROR: &str = "Internal error: integer overflow in cycle";
    /// Default value for the cycle's event limit option.
    const EVENT_LIMIT_DEFAULT: usize = 0x1000;

    /// Create a Cycle from a mini-notation string, using an unseeded random number generator
    /// and the default event limit setting.
    ///
    /// Returns a parse error, when the given string is not a valid mini notation expression.
    pub fn from(input: &str) -> Result<Self, String> {
        Parse::from_rule(Rule::mini, input).and_then(|root_pair| {
            let root = Parse::step(root_pair)?;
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
        let mut channels = events.into_flat_channels();
        Events::fill_rests(&mut channels);

        #[cfg(test)]
        {
            println!("\nOUTPUT");
            let channel_count = channels.len();
            for (ci, channel) in channels.iter().enumerate() {
                if channel_count > 1 {
                    println!(" /{}", ci);
                }
                for (i, event) in channel.iter().enumerate() {
                    println!("  │{:02}│ {} {}", i, event, event.hold);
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
    pub length: Fraction,
    pub span: Span,
    pub value: Constant,
    pub string: Rc<str>,
    pub targets: Vec<Target>,
    pub hold: bool,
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

    pub fn is_hold(&self) -> bool {
        self.hold
    }

    fn extend(&mut self, next: &Event) {
        self.length += next.length;
        self.span.end = next.span.end
    }

    fn with_span(mut self, start: Fraction, end: Fraction) -> Self {
        self.span = Span::new(start, end);
        self.length = self.span.length();
        self
    }
}

impl Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_fmt(format_args!(
            "{:?} ({}) [{}]",
            self.string, self.length, self.span
        ))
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
            hold: false,
        }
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

/// Time span for musical events within Cycles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: Fraction,
    pub end: Fraction,
}

impl Default for Span {
    fn default() -> Self {
        Span {
            start: Fraction::ZERO,
            end: Fraction::ONE,
        }
    }
}

// #[cfg(test)]
impl Display for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:.3} -> {:.3}", self.start, self.end)
    }
}

impl Span {
    pub fn new(start: Fraction, end: Fraction) -> Self {
        Self { start, end }
    }

    pub fn start(&self) -> Fraction {
        self.start
    }

    pub fn end(&self) -> Fraction {
        self.end
    }

    pub fn length(&self) -> Fraction {
        self.end - self.start
    }

    /// transforms the span to 0..1 based on an outer span
    /// assumes self is inside outer
    pub fn normalize(&mut self, outer: &Span) {
        let outer_length = outer.length();
        if outer_length != Fraction::ZERO {
            self.start = (self.start - outer.start) / outer_length;
            self.end = (self.end - outer.start) / outer_length;
        } else {
            self.start = Fraction::ZERO;
            self.end = Fraction::ZERO;
        }
    }

    pub fn includes(&self, span: &Span) -> bool {
        self.start <= span.start && span.start < self.end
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

    fn whole_range(&self) -> std::ops::Range<u32> {
        let start = self.start.floor().to_u32().unwrap_or_default();
        let end = self.end.ceil().to_u32().unwrap_or_default();
        start..end
    }

    fn overlaps(&self, span: &Span) -> bool {
        self.start < span.end && span.start < self.end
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

#[derive(Debug, Clone)]
struct MultiEvents {
    pub length: Fraction,
    pub span: Span,
    pub events: Vec<Events>,
}

impl MultiEvents {
    fn new(events: Vec<Events>) -> Self {
        Self {
            events,
            length: Fraction::ONE,
            span: Span::default(),
        }
    }
    /// Fits a list of events into a Span of 0..1
    fn subdivide_lengths(&mut self) {
        let length = self
            .events
            .iter()
            .fold(Fraction::ZERO, |l, e| l + e.length());

        let step_size = if length.is_zero() {
            Fraction::ZERO
        } else {
            Fraction::ONE / length
        };
        self.events.iter_mut().fold(Fraction::ZERO, |start, e| {
            let length = {
                let l = e.length_mut();
                *l *= step_size;
                *l
            };
            let span = e.span_mut();
            span.start = start;
            span.end = start + length;
            span.end
        });
    }
    fn subdivided(mut self) -> Self {
        self.subdivide_lengths();
        self
    }
}

#[derive(Debug, Clone)]
struct PolyEvents {
    pub length: Fraction,
    pub span: Span,
    pub channels: Vec<Events>,
}

impl PolyEvents {
    fn new(channels: Vec<Events>) -> Self {
        Self {
            length: Fraction::ONE,
            span: Span::default(),
            channels,
        }
    }
}

#[derive(Clone, Debug)]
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
            hold: false,
        })
    }

    fn named(name: &str) -> Self {
        Events::Single(Event {
            length: Fraction::ONE,
            span: Span::default(),
            string: Rc::from(name),
            value: Constant::Name(Rc::from(name)),
            targets: vec![],
            hold: false,
        })
    }

    fn poly(channels: Vec<Events>) -> Self {
        Self::Poly(PolyEvents::new(channels)).collapsed()
    }

    fn multi(events: Vec<Events>) -> Self {
        Self::Multi(MultiEvents::new(events)).collapsed()
    }

    fn length(&self) -> &Fraction {
        match self {
            Events::Single(s) => &s.length,
            Events::Multi(m) => &m.length,
            Events::Poly(p) => &p.length,
        }
    }

    fn length_mut(&mut self) -> &mut Fraction {
        match self {
            Events::Single(s) => &mut s.length,
            Events::Multi(m) => &mut m.length,
            Events::Poly(p) => &mut p.length,
        }
    }

    fn with_length(mut self, length: Fraction) -> Self {
        *self.length_mut() = length;
        self
    }

    fn first(&self) -> Option<&Event> {
        match self {
            Events::Single(s) => Some(s),
            Events::Multi(m) => m.events.first().and_then(Self::first),
            Events::Poly(p) => p.channels.first().and_then(Self::first),
        }
    }

    fn span(&self) -> &Span {
        match self {
            Events::Single(s) => &s.span,
            Events::Multi(m) => &m.span,
            Events::Poly(p) => &p.span,
        }
    }

    fn span_mut(&mut self) -> &mut Span {
        match self {
            Events::Single(s) => &mut s.span,
            Events::Multi(m) => &mut m.span,
            Events::Poly(p) => &mut p.span,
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
    // fills rests into gaps inside channels above the first
    fn fill_rests(channels: &mut [Vec<Event>]) {
        if channels.len() > 1 {
            for channel in channels.iter_mut() {
                if channel.is_empty() {
                    channel.push(Event::default());
                    continue;
                }

                let len = channel.len();
                let old = std::mem::take(channel);
                let new = Vec::with_capacity(len);

                *channel = old.into_iter().fold(new, |mut cs, e| {
                    if let Some(last) = cs.last() {
                        if last.span.end != e.span.start {
                            cs.push(Event::default().with_span(last.span.end, e.span.start))
                        }
                    } else if e.span.start != Fraction::ZERO {
                        cs.push(Event::default().with_span(Fraction::ZERO, e.span.start))
                    }
                    cs.push(e);
                    cs
                });

                if let Some(last) = channel.last() {
                    if last.span.end != Fraction::ONE {
                        channel.push(Event::default().with_span(last.span.end, Fraction::ONE))
                    }
                }
            }
        }
    }

    /// Removes Holds in all channels by extending preceding events
    fn merge(channels: &mut [Vec<Event>]) {
        for events in channels.iter_mut() {
            Self::merge_holds(events);
        }
    }

    fn collapsed(self) -> Self {
        match &self {
            Events::Single(_) => self,
            Events::Multi(MultiEvents { events, .. })
            | Events::Poly(PolyEvents {
                channels: events, ..
            }) => {
                if events.len() < 2 {
                    events.first().unwrap_or(&Self::empty()).to_owned()
                } else {
                    self
                }
            }
        }
    }
}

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
                let left_channels = Self::output(step, state, cycle, limit, true, vars)?
                    .transformed(&Span::default())
                    .into_flat_channels();
                let target_channels = Self::output(target_step, state, cycle, limit, true, vars)?
                    .transformed(&Span::default())
                    .into_flat_channels();

                // iterate over channels from both sides to create necessary new stacks if the right side is polyphonic
                // let mut channel_events: Vec<Events> = Vec::with_capacity(target_channels.len());
                // put all the resulting events back together
                Ok(Events::poly(
                    target_channels
                        .into_iter()
                        .flat_map(|channel| {
                            left_channels
                                .iter()
                                .map(|left_channel| {
                                    let mut cloned_left = left_channel.clone();
                                    Self::apply_targets(&mut cloned_left, &channel, target_kind);
                                    Events::multi(
                                        cloned_left.into_iter().map(Events::Single).collect(),
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                        .collect::<Vec<_>>(),
                ))
            }
        }
    }

    fn scaled_span(cycle: u32, mult: Fraction) -> Result<Span, String> {
        let a = Fraction::from_u32(cycle).ok_or(Self::OVERFLOW_ERROR)? * mult;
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
                        Fraction::from_u32(cycle).ok_or(Self::OVERFLOW_ERROR)?,
                        Fraction::from_u32(cycle + 1).ok_or(Self::OVERFLOW_ERROR)?,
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
                let span = Self::scaled_span(cycle, mult.abs())?;
                Ok(Self::output_span(step, state, &span, limit, overlap, vars)?.normalized(&span))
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
                                    .normalized(&span))
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        Ok(Events::multi(events))
                    })
                    .collect::<Result<Vec<Events>, String>>()?;

                // put all the resulting events back together
                Ok(Events::poly(channels))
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
                    hold: false,
                })
            }
            Step::Subdivision(sd) => {
                if sd.steps.is_empty() {
                    Events::empty()
                } else {
                    Events::Multi(
                        MultiEvents::new(sd.steps.iter().try_fold(
                            Vec::with_capacity(sd.steps.len()),
                            |mut ls: Vec<Events>, s| -> Result<Vec<Events>, String> {
                                ls.push(match (s, ls.last()) {
                                    (Step::Repeat, last) => {
                                        last.cloned().unwrap_or(Events::empty())
                                    }
                                    _ => Self::output(s, state, cycle, limit, overlap, vars)?,
                                });
                                Ok(ls)
                            },
                        )?)
                        .subdivided(),
                    )
                    .collapsed()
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
                    )
                }
            }
            Step::Stack(st) => Events::poly(
                st.stack
                    .iter()
                    .map(|s| Self::output(s, state, cycle, limit, overlap, vars))
                    .collect::<Result<_, _>>()?,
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

                Events::Multi(MultiEvents::new(events).subdivided()).collapsed()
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

    #[cfg(test)]
    fn print(&self) {
        Self::print_steps(&self.root, 0);
    }
}
