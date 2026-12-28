use std::{collections::HashSet, rc::Rc};

use crate::tidal::value::{Constant, TargetKind};

type Fraction = num_rational::Rational32;

// -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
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
    Indexed(Indexed),
}

impl Default for Step {
    fn default() -> Self {
        Self::Single(Single::default())
    }
}

impl Step {
    pub(crate) fn constant(constant: Constant, string: Option<&str>) -> Self {
        Self::Single(Single {
            value: constant,
            string: Rc::from(string.unwrap_or_default()),
        })
    }

    pub(crate) fn collect_vars(&self) -> HashSet<Rc<str>> {
        let mut vars = HashSet::new();
        self.get_vars(&mut vars);
        vars
    }

    pub(crate) fn rest() -> Self {
        Self::Single(Single {
            value: Constant::Rest,
            string: Rc::from("~"),
        })
    }

    pub(crate) fn subdivision(steps: Vec<Self>) -> Self {
        Self::Subdivision(Subdivision { steps })
    }

    pub(crate) fn alternating(steps: Vec<Self>) -> Self {
        Self::polymeter(
            vec![steps],
            Some(Self::constant(Constant::Integer(1), None)),
        )
    }
    pub(crate) fn polymeter(stack: Vec<Vec<Self>>, count: Option<Self>) -> Self {
        Self::Polymeter(Polymeter {
            stack: stack.into_iter().map(Self::subdivision).collect(),
            count: count.map(Box::new),
        })
    }

    pub(crate) fn subdivision_with_index(steps: Vec<Self>, index: Option<Self>) -> Self {
        if let Some(index) = index {
            Self::Indexed(Indexed {
                steps: Box::new(Self::subdivision(steps)),
                index: Box::new(index),
            })
        } else {
            Self::subdivision(steps)
        }
    }

    pub(crate) fn alternating_with_index(steps: Vec<Self>, index: Option<Self>) -> Self {
        Self::alternating(if let Some(index) = index {
            steps
                .into_iter()
                .map(|s| {
                    Step::SpeedExpression(SpeedExpression {
                        op: SpeedOp::Fast(),
                        step: Box::new(s),
                        mult: Box::new(index.clone()),
                    })
                })
                .collect()
        } else {
            steps
        })
    }

    pub(crate) fn static_range(start: i32, end: i32) -> Self {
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
    pub(crate) fn inner_steps(&self) -> Vec<&Step> {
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
            Step::Indexed(i) => vec![&i.steps, &i.index],
        }
    }

    #[cfg(test)]
    pub(crate) fn print_steps(step: &Step, level: usize) {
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
            Step::Indexed(sd) => format!("Indexed [{:?}]", sd.index.as_ref()),
        };
        println!("{} {}", indent_lines(level), name);
        for step in step.inner_steps() {
            Self::print_steps(step, level + 1)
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
            Step::Indexed(i) => {
                i.steps.get_vars(vars);
                i.index.get_vars(vars);
            }
        }
    }
}

// -------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Single {
    pub(crate) value: Constant,
    pub(crate) string: Rc<str>,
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
pub(crate) struct Subdivision {
    pub(crate) steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Polymeter {
    // a list of exclusively Subdivision steps
    pub(crate) stack: Vec<Step>,
    pub(crate) count: Option<Box<Step>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choices {
    pub(crate) choices: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stack {
    pub(crate) stack: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpeedOp {
    Fast(), // *
    Slow(), // /
    Fit(Fraction),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Operator {
    Speed(SpeedOp),
    Replicate(), // !
    Weight(),    // @
    Target(),    // :
    Bjorklund(), // (p,s,r)
    Degrade(),   // ?
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpeedExpression {
    pub(crate) op: SpeedOp,
    pub(crate) step: Box<Step>,
    pub(crate) mult: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Weighted {
    pub(crate) step: Box<Step>,
    pub(crate) weight: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Replicated {
    pub(crate) step: Box<Step>,
    pub(crate) repeats: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Degraded {
    pub(crate) step: Box<Step>,
    pub(crate) chance: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Targeted {
    pub(crate) step: Box<Step>,
    pub(crate) kind: Option<TargetKind>,
    pub(crate) target: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bjorklund {
    pub(crate) left: Box<Step>,
    pub(crate) steps: Box<Step>,
    pub(crate) pulses: Box<Step>,
    pub(crate) rotation: Option<Box<Step>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ranged {
    pub(crate) start: Box<Step>,
    pub(crate) end: Box<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Indexed {
    pub steps: Box<Step>,
    pub index: Box<Step>,
}
