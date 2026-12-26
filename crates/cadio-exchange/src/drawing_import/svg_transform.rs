//! 2D affine transform parsing and composition for SVG 1.1 `transform` attributes.
//!
//! Supports all standard SVG 1.1 transform functions (`translate`, `scale`, `rotate`,
//! `skewX`, `skewY`, `matrix`) and accumulates ancestor `<g transform="...">` stacks
//! deterministically.

use cadio_model::DrawingImportError;

/// Standard SVG 1.1 2D affine transform matrix `[a, b, c, d, e, f]`:
/// `x' = a * x + c * y + e`, `y' = b * x + d * y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Affine2D {
    pub(super) a: f64,
    pub(super) b: f64,
    pub(super) c: f64,
    pub(super) d: f64,
    pub(super) e: f64,
    pub(super) f: f64,
}

impl Default for Affine2D {
    fn default() -> Self {
        Self::identity()
    }
}

impl Affine2D {
    pub(super) const fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    /// Compose `self * rhs` (applies `rhs` first, then `self`, matching SVG attribute order).
    pub(super) fn then(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    pub(super) fn apply(self, pt: [f64; 2]) -> [f64; 2] {
        [
            self.a * pt[0] + self.c * pt[1] + self.e,
            self.b * pt[0] + self.d * pt[1] + self.f,
        ]
    }

    /// Upper bound on linear stretch factor (used to bound chord tolerance under transform).
    pub(super) fn max_linear_scale(self) -> f64 {
        let sx = self.a.hypot(self.b);
        let sy = self.c.hypot(self.d);
        sx.max(sy).max(1e-9)
    }

    /// Returns `Some(scale)` when the linear part is an isotropic similarity (preserves circles).
    pub(super) fn uniform_scale(self) -> Option<f64> {
        let sx = self.a.hypot(self.b);
        let sy = self.c.hypot(self.d);
        if sx <= 1e-12 || sy <= 1e-12 {
            return None;
        }
        let dot = self.a * self.c + self.b * self.d;
        let max_s = sx.max(sy);
        if (sx - sy).abs() <= 1e-6 * max_s && dot.abs() <= 1e-6 * max_s * max_s {
            Some(0.5 * (sx + sy))
        } else {
            None
        }
    }

    fn translate(tx: f64, ty: f64) -> Self {
        Self {
            e: tx,
            f: ty,
            ..Self::identity()
        }
    }

    fn scale(sx: f64, sy: f64) -> Self {
        Self {
            a: sx,
            d: sy,
            ..Self::identity()
        }
    }

    fn rotate(deg: f64) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }
}

/// Parse an SVG 1.1 `transform="..."` attribute list left-to-right into a composed [`Affine2D`].
pub(super) fn parse_svg_transform(raw: &str, line: usize) -> Result<Affine2D, DrawingImportError> {
    let mut acc = Affine2D::identity();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let Some(open) = rest.find('(') else {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("invalid SVG transform `{raw}`"),
            });
        };
        let op = rest[..open].trim();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("unterminated SVG transform `{op}(...`"),
            });
        };
        let args_str = &after_open[..close];
        let nums: Result<Vec<f64>, _> = args_str
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(str::parse::<f64>)
            .collect();
        let nums = nums.map_err(|_| DrawingImportError::Malformed {
            line,
            what: format!("non-numeric argument in SVG transform `{op}({args_str})`"),
        })?;
        if nums.iter().any(|v| !v.is_finite()) {
            return Err(DrawingImportError::Malformed {
                line,
                what: format!("non-finite argument in SVG transform `{op}`"),
            });
        }
        let step = match op {
            "translate" => match nums.as_slice() {
                [tx] => Affine2D::translate(*tx, 0.0),
                [tx, ty] => Affine2D::translate(*tx, *ty),
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG translate() expects 1 or 2 args, got {}", nums.len()),
                    });
                }
            },
            "scale" => match nums.as_slice() {
                [s] => Affine2D::scale(*s, *s),
                [sx, sy] => Affine2D::scale(*sx, *sy),
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG scale() expects 1 or 2 args, got {}", nums.len()),
                    });
                }
            },
            "rotate" => match nums.as_slice() {
                [deg] => Affine2D::rotate(*deg),
                [deg, cx, cy] => Affine2D::translate(*cx, *cy)
                    .then(Affine2D::rotate(*deg))
                    .then(Affine2D::translate(-*cx, -*cy)),
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG rotate() expects 1 or 3 args, got {}", nums.len()),
                    });
                }
            },
            "skewX" => match nums.as_slice() {
                [deg] => Affine2D {
                    c: deg.to_radians().tan(),
                    ..Affine2D::identity()
                },
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG skewX() expects 1 arg, got {}", nums.len()),
                    });
                }
            },
            "skewY" => match nums.as_slice() {
                [deg] => Affine2D {
                    b: deg.to_radians().tan(),
                    ..Affine2D::identity()
                },
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG skewY() expects 1 arg, got {}", nums.len()),
                    });
                }
            },
            "matrix" => match nums.as_slice() {
                [a, b, c, d, e, f] => Affine2D {
                    a: *a,
                    b: *b,
                    c: *c,
                    d: *d,
                    e: *e,
                    f: *f,
                },
                _ => {
                    return Err(DrawingImportError::Malformed {
                        line,
                        what: format!("SVG matrix() expects 6 args, got {}", nums.len()),
                    });
                }
            },
            other => {
                return Err(DrawingImportError::Malformed {
                    line,
                    what: format!("unsupported SVG transform function `{other}`"),
                });
            }
        };
        acc = acc.then(step);
        rest = &after_open[close + 1..];
    }
    Ok(acc)
}
