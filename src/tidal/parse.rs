use pest::{iterators::Pair, Parser};
use pest_derive::Parser;
use std::rc::Rc;

use crate::tidal::{
    step::{
        Bjorklund, Choices, Degraded, Operator, Ranged, Replicated, Single, SpeedExpression,
        SpeedOp, Stack, Step, Targeted, Weighted,
    },
    value::{Constant, Pitch, Target, TargetKind},
};

// -------------------------------------------------------------------------------------------------

#[derive(Parser)]
#[grammar = "tidal/cycle.pest"]
pub(crate) struct Parse {}

impl Parse {
    pub(crate) fn from_rule(rule: Rule, input: &'_ str) -> Result<Pair<'_, Rule>, String> {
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

    /// the errors here should be unreachable unless there is a bug in the pest grammar
    /// recursively parse a pair as a Step
    pub(crate) fn step(pair: Pair<Rule>) -> Result<Step, String> {
        match pair.as_rule() {
            Rule::variable => Self::variable(pair),
            Rule::single => Ok(Self::single(pair)?),
            Rule::repeat => Ok(Step::Repeat),
            Rule::subdivision | Rule::mini => Self::group(pair, Step::subdivision_with_index),
            Rule::alternating => Self::group(pair, Step::alternating_with_index),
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
            .map(|variable_pair| -> Result<Step, String> {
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

    fn note(note: char) -> Option<u8> {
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

    fn pitch(pair: Pair<Rule>) -> Pitch {
        let mut pitch = Pitch { note: 0, octave: 4 };
        let mut mark: i8 = 0;
        for p in pair.into_inner() {
            match p.as_rule() {
                Rule::note => {
                    if let Some(c) = String::from(p.as_str()).to_ascii_lowercase().chars().next() {
                        pitch.note = Self::note(c).unwrap_or(pitch.note)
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

    fn integer(str: &str) -> Result<i32, String> {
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

    fn float(str: &str) -> Result<f64, String> {
        str.parse::<f64>().map_err(|err| err.to_string())
    }

    fn target(pair: Pair<Rule>) -> Result<Step, String> {
        let name = pair
            .as_str()
            .get(0..1)
            .ok_or_else(|| format!("error in grammar, missing target key in pair\n{:?}", pair))?;
        let value =
            pair.clone().into_inner().next().ok_or_else(|| {
                format!("error in grammar, missing target value in pair\n{:?}", pair)
            })?;

        let target = match (name, value.as_rule()) {
            ("#", Rule::integer) => Target::Index(Self::integer(value.as_str())?),
            ("#", Rule::variable) => return Self::variable_target(pair, name, TargetKind::Index),
            ("#", _) => {
                return Err("error in grammar, unexpected rule for target index".to_string());
            }
            (_, Rule::float) => Target::NamedFloat(Rc::from(name), Self::float(value.as_str())?),
            (_, Rule::variable) => {
                return Self::variable_target(pair, name, TargetKind::Named(Rc::from(name)));
            }
            (_, _) => {
                return Err(format!(
                    "error in grammar, unexpected rule for target float\n{:?}",
                    pair.as_rule()
                ));
            }
        };
        Ok(Step::Single(Single {
            value: Constant::Target(target),
            string: Rc::from(name),
        }))
    }

    /// parse a pair inside a single as a value
    fn single(pair: Pair<Rule>) -> Result<Step, String> {
        let pair = pair
            .clone()
            .into_inner()
            .next()
            .ok_or_else(|| format!("error in grammar, empty single {}", pair))?;

        let string = Rc::from(pair.as_str());

        let constant = match pair.as_rule() {
            Rule::integer => Self::integer(pair.as_str()).map(Constant::Integer)?,
            Rule::float => Self::float(pair.as_str()).map(Constant::Float)?,
            Rule::number => pair
                .into_inner()
                .next()
                .map(|n| match n.as_rule() {
                    Rule::integer => Self::integer(n.as_str()).map(Constant::Integer),
                    Rule::float => Self::float(n.as_str()).map(Constant::Float),
                    _ => Err(format!("unrecognized number\n{:?}", n)),
                })
                .unwrap_or(Err("error in grammar, empty number".to_string()))?,
            Rule::hold => Constant::Hold,
            Rule::rest => Constant::Rest,
            Rule::name => Constant::Name(Rc::from(pair.as_str())),
            Rule::pitch => Constant::Pitch(Self::pitch(pair)),
            Rule::chord => {
                let mut pitch = Pitch { note: 0, octave: 4 };
                let mut mode = "";
                for p in pair.into_inner() {
                    match p.as_rule() {
                        Rule::pitch => {
                            pitch = Self::pitch(p);
                        }
                        Rule::mode => {
                            mode = p.as_str();
                        }
                        _ => (),
                    }
                }
                Constant::Chord(pitch, Rc::from(mode))
            }
            Rule::target => return Self::target(pair),
            _ => return Err(format!("unrecognized single value\n{:?}", pair)),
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

    fn group(pair: Pair<Rule>, fun: fn(Vec<Step>, Option<Step>) -> Step) -> Result<Step, String> {
        let (stacked_pairs, count_pairs): (Vec<Pair<Rule>>, Vec<Pair<Rule>>) = pair
            .into_inner()
            .partition(|p| p.as_rule() != Rule::index_tail);

        let stacks = Self::stacks(stacked_pairs)?;

        let index = Self::index_tail(count_pairs)?;

        match stacks.len() {
            0 => Ok(Step::rest()),
            1 => {
                let steps = stacks.first().unwrap();
                if steps.is_empty() {
                    Ok(Step::rest())
                } else {
                    Ok(fun(steps.to_owned(), index))
                }
            }
            _ => Ok(Step::Stack(Stack {
                stack: stacks
                    .into_iter()
                    .map(|steps| fun(steps, index.clone()))
                    .collect(),
            })),
        }
    }

    fn index_tail(pairs: Vec<Pair<Rule>>) -> Result<Option<Step>, String> {
        pairs
            .first()
            .cloned()
            .map(|first| {
                first
                    .into_inner()
                    .next()
                    .map(|index| Self::step(index).map(Some))
                    .unwrap_or(Err("error in grammar, missing index tail".to_string()))
            })
            .unwrap_or(Ok(None))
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
            .partition(|p| p.as_rule() != Rule::index_tail);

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

        let start_step = Self::integer_or_variable(start_pair)?;
        let end_step = Self::integer_or_variable(end_pair)?;

        match (&start_step, &end_step) {
            (
                Step::Single(Single { value: start, .. }),
                Step::Single(Single { value: end, .. }),
            ) => Ok(Step::static_range(
                start.to_integer().unwrap_or_default(),
                end.to_integer().unwrap_or_default(),
            )),
            _ => Ok(Step::Ranged(Ranged {
                start: Box::new(start_step),
                end: Box::new(end_step),
            })),
        }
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

    fn operator(pair: Pair<Rule>) -> Result<Operator, String> {
        match pair.as_rule() {
            Rule::op_degrade => Ok(Operator::Degrade()),
            Rule::op_replicate => Ok(Operator::Replicate()),
            Rule::op_weight => Ok(Operator::Weight()),
            Rule::op_fast => Ok(Operator::Speed(SpeedOp::Fast())),
            Rule::op_slow => Ok(Operator::Speed(SpeedOp::Slow())),
            Rule::op_target => Ok(Operator::Target()),
            Rule::op_bjorklund => Ok(Operator::Bjorklund()),
            _ => Err(format!("unsupported operator: {:?}", pair.as_rule())),
        }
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
            left = match Self::operator(op_pair.clone())? {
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
}

#[cfg(test)]
pub(crate) fn indent_lines(level: usize) -> String {
    let mut lines = String::new();
    for i in 0..level {
        lines += [" │", " |"][i % 2];
    }
    lines
}

#[test]
fn constant_literals() -> Result<(), String> {
    fn constant_from(input: &str) -> Result<Constant, String> {
        Parse::from_rule(Rule::constant_literal, input).and_then(|root| {
            let string = root.as_str();
            match Parse::single(root)? {
                Step::Single(single) => Ok(single.value),
                _ => Err(format!("single constant expected, found {}", string)),
            }
        })
    }
    assert_eq!(
        constant_from("c3")?,
        Constant::Pitch(Pitch { note: 0, octave: 3 })
    );
    assert_eq!(
        constant_from("v0.5")?,
        Constant::Target(Target::NamedFloat("v".into(), 0.5))
    );
    assert_eq!(constant_from("1.0")?, Constant::Float(1.0));
    assert_eq!(constant_from("3.75")?, Constant::Float(3.75));
    assert_eq!(constant_from("8")?, Constant::Integer(8));
    assert_eq!(constant_from("~")?, Constant::Rest);
    assert_eq!(constant_from("_")?, Constant::Hold);
    assert_eq!(constant_from("name")?, Constant::Name("name".into()));

    assert!(constant_from("$param").is_err());
    assert!(constant_from("[1 2 3]").is_err());
    assert!(constant_from("<1 2 3>").is_err());
    assert!(constant_from("{{a b c}}%2").is_err());
    assert!(constant_from("2 _ 3").is_err());
    Ok(())
}
