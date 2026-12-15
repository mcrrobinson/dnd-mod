//! The subset of Molang the mod's animations use: numbers, `+ - * /`, parentheses, unary minus,
//! `query.anim_time` (seconds into the animation), `query.life_time`, `query.ground_speed`, and the
//! `math.` functions `sin`/`cos` (degrees, as Molang's), `abs`, `min`, `max`, `clamp`, `sqrt`,
//! `floor`, `ceil`, `round`, `lerp`, `pi`. Names are case-insensitive; `q.` and `query.` are the same.

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f32),
    Var(Var),
    Neg(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Var {
    AnimTime,
    LifeTime,
    GroundSpeed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Func {
    Sin,
    Cos,
    Abs,
    Min,
    Max,
    Clamp,
    Sqrt,
    Floor,
    Ceil,
    Round,
    Lerp,
}

/// What an expression reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    pub anim_time: f32,
    pub life_time: f32,
    pub ground_speed: f32,
}

impl Expr {
    pub fn eval(&self, cx: &Ctx) -> f32 {
        match self {
            Expr::Num(n) => *n,
            Expr::Var(Var::AnimTime) => cx.anim_time,
            Expr::Var(Var::LifeTime) => cx.life_time,
            Expr::Var(Var::GroundSpeed) => cx.ground_speed,
            Expr::Neg(e) => -e.eval(cx),
            Expr::Bin(op, a, b) => {
                let (a, b) = (a.eval(cx), b.eval(cx));
                match op {
                    Op::Add => a + b,
                    Op::Sub => a - b,
                    Op::Mul => a * b,
                    Op::Div => {
                        if b == 0.0 {
                            0.0
                        } else {
                            a / b
                        }
                    }
                }
            }
            Expr::Call(f, args) => {
                let arg = |i: usize| args.get(i).map_or(0.0, |e| e.eval(cx));
                match f {
                    Func::Sin => arg(0).to_radians().sin(),
                    Func::Cos => arg(0).to_radians().cos(),
                    Func::Abs => arg(0).abs(),
                    Func::Min => arg(0).min(arg(1)),
                    Func::Max => arg(0).max(arg(1)),
                    Func::Clamp => arg(0).max(arg(1)).min(arg(2)),
                    Func::Sqrt => arg(0).max(0.0).sqrt(),
                    Func::Floor => arg(0).floor(),
                    Func::Ceil => arg(0).ceil(),
                    Func::Round => arg(0).round(),
                    Func::Lerp => arg(0) + (arg(1) - arg(0)) * arg(2),
                }
            }
        }
    }

    /// The value when it reads nothing, for folding constants at load.
    pub fn constant(&self) -> Option<f32> {
        match self {
            Expr::Num(n) => Some(*n),
            _ => None,
        }
    }
}

pub fn parse(text: &str) -> Result<Expr, String> {
    let lower = text.trim().to_ascii_lowercase();
    let mut p = Parser {
        s: lower.as_bytes(),
        i: 0,
    };
    let e = p.expr()?;
    p.ws();
    // A trailing `;` ends a Molang statement.
    if p.peek() == Some(b';') {
        p.i += 1;
        p.ws();
    }
    if p.i != p.s.len() {
        return Err(format!("unexpected '{}' in molang '{text}'", &lower[p.i..]));
    }
    Ok(fold(e))
}

/// Folds constant subexpressions so plain numbers in strings cost nothing per frame.
fn fold(e: Expr) -> Expr {
    match e {
        Expr::Neg(inner) => match fold(*inner) {
            Expr::Num(n) => Expr::Num(-n),
            other => Expr::Neg(Box::new(other)),
        },
        Expr::Bin(op, a, b) => {
            let (a, b) = (fold(*a), fold(*b));
            if let (Some(_), Some(_)) = (a.constant(), b.constant()) {
                let v = Expr::Bin(op, Box::new(a), Box::new(b)).eval(&Ctx::default());
                Expr::Num(v)
            } else {
                Expr::Bin(op, Box::new(a), Box::new(b))
            }
        }
        Expr::Call(f, args) => {
            let args: Vec<Expr> = args.into_iter().map(fold).collect();
            if args.iter().all(|a| a.constant().is_some()) {
                Expr::Num(Expr::Call(f, args).eval(&Ctx::default()))
            } else {
                Expr::Call(f, args)
            }
        }
        other => other,
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn expr(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        loop {
            self.ws();
            let op = match self.peek() {
                Some(b'+') => Op::Add,
                Some(b'-') => Op::Sub,
                _ => return Ok(left),
            };
            self.i += 1;
            let right = self.term()?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            self.ws();
            let op = match self.peek() {
                Some(b'*') => Op::Mul,
                Some(b'/') => Op::Div,
                _ => return Ok(left),
            };
            self.i += 1;
            let right = self.unary()?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        self.ws();
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                Ok(Expr::Neg(Box::new(self.unary()?)))
            }
            Some(b'+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.atom(),
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        self.ws();
        match self.peek() {
            Some(b'(') => {
                self.i += 1;
                let e = self.expr()?;
                self.ws();
                if self.peek() != Some(b')') {
                    return Err("missing ')'".into());
                }
                self.i += 1;
                Ok(e)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == b'.') {
                    self.i += 1;
                }
                let text = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                text.parse::<f32>()
                    .map(Expr::Num)
                    .map_err(|_| format!("bad number '{text}'"))
            }
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.i;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
                {
                    self.i += 1;
                }
                let name = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
                self.ws();
                if self.peek() == Some(b'(') {
                    self.i += 1;
                    let mut args = Vec::new();
                    self.ws();
                    if self.peek() == Some(b')') {
                        self.i += 1;
                    } else {
                        loop {
                            args.push(self.expr()?);
                            self.ws();
                            match self.peek() {
                                Some(b',') => self.i += 1,
                                Some(b')') => {
                                    self.i += 1;
                                    break;
                                }
                                _ => return Err(format!("bad arguments to {name}")),
                            }
                        }
                    }
                    let f = match name {
                        "math.sin" => Func::Sin,
                        "math.cos" => Func::Cos,
                        "math.abs" => Func::Abs,
                        "math.min" => Func::Min,
                        "math.max" => Func::Max,
                        "math.clamp" => Func::Clamp,
                        "math.sqrt" => Func::Sqrt,
                        "math.floor" => Func::Floor,
                        "math.ceil" => Func::Ceil,
                        "math.round" => Func::Round,
                        "math.lerp" => Func::Lerp,
                        other => return Err(format!("unknown function {other}")),
                    };
                    return Ok(Expr::Call(f, args));
                }
                match name {
                    "query.anim_time" | "q.anim_time" => Ok(Expr::Var(Var::AnimTime)),
                    "query.life_time" | "q.life_time" => Ok(Expr::Var(Var::LifeTime)),
                    "query.ground_speed" | "q.ground_speed" => Ok(Expr::Var(Var::GroundSpeed)),
                    "math.pi" => Ok(Expr::Num(std::f32::consts::PI)),
                    other => Err(format!("unknown name {other}")),
                }
            }
            _ => Err(format!("unexpected input at {}", self.i)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, t: f32) -> f32 {
        parse(text).unwrap().eval(&Ctx {
            anim_time: t,
            ..Ctx::default()
        })
    }

    #[test]
    fn sin_takes_degrees() {
        assert!((at("math.sin(query.anim_time*360)*25", 0.25) - 25.0).abs() < 1e-4);
        assert!((at("-math.cos(90)", 0.0)).abs() < 1e-6);
    }

    #[test]
    fn precedence_and_folding() {
        assert_eq!(at("1 + 2 * 3", 0.0), 7.0);
        assert_eq!(at("(1 + 2) * 3", 0.0), 9.0);
        assert_eq!(at("-2 - -3", 0.0), 1.0);
        assert_eq!(parse("2*3+math.max(1, 4)").unwrap(), Expr::Num(10.0));
        assert_eq!(at("Q.Anim_Time * 2", 1.5), 3.0);
    }

    #[test]
    fn rejects_unknown_names() {
        assert!(parse("query.foo").is_err());
        assert!(parse("math.sin(1").is_err());
    }
}
