//! STEP length and plane-angle unit resolution (`SI_UNIT`, `CONVERSION_BASED_UNIT`,
//! `MEASURE_WITH_UNIT`, `LENGTH_MEASURE_WITH_UNIT`, `PLANE_ANGLE_MEASURE_WITH_UNIT`,
//! and per-representation `GLOBAL_UNIT_ASSIGNED_CONTEXT`).

use super::*;

/// Millimetres represented by one `SI_UNIT(prefix, name)` of length.
pub(super) fn si_millimetres(prefix: &str, name: &str) -> Result<f64, StepError> {
    if name != ".METRE." {
        return Err(StepError::Unsupported(format!(
            "SI_UNIT({prefix},{name}) is not a unit of length"
        )));
    }
    match prefix {
        ".MILLI." => Ok(1.0),
        ".CENTI." => Ok(10.0),
        ".DECI." => Ok(100.0),
        "$" => Ok(1000.0),
        other => Err(StepError::Unsupported(format!(
            "SI_UNIT({other},{name}) is not a prefix this subset reads"
        ))),
    }
}

/// Whether a `CONVERSION_BASED_UNIT` name denotes a plane-angle unit rather than a length unit.
fn is_angle_unit_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_uppercase().as_str(),
        "DEGREE" | "DEGREES" | "DEG" | "RADIAN" | "RADIANS" | "ARCMINUTE" | "ARCSECOND"
    )
}

impl Part21 {
    /// Validate every unit definition declared in the file so invalid conversion factors,
    /// unknown base units, or cyclic chains are refused in Stage 1.
    pub(super) fn validate_units(&self) -> Result<(), StepError> {
        self.length_unit()?;
        for &unit_id in self.conversion_units.keys() {
            let mut visited = BTreeSet::new();
            self.resolve_length_unit_id(unit_id, &mut visited)?;
        }
        for &unit_id in self.angle_conversion_units.keys() {
            let mut visited = BTreeSet::new();
            self.resolve_angle_unit_id(unit_id, &mut visited)?;
        }
        if let Some(measure) = self.angle_conversion {
            let mut visited = BTreeSet::new();
            self.resolve_angle_measure(measure, &mut visited)?;
        }
        Ok(())
    }

    /// The file's primary length unit in millimetres.
    ///
    /// A `CONVERSION_BASED_UNIT` (such as `INCH = 25.4 mm`, `FOOT = 304.8 mm`, `MIL = 0.0254 mm`)
    /// takes precedence over `SI_UNIT` when both appear in a single-context file because the SI
    /// unit is typically the conversion base.
    pub(super) fn length_unit(&self) -> Result<f64, StepError> {
        if let Some(measure) = self.conversion {
            let mut visited = BTreeSet::new();
            return self.resolve_length_measure(measure, &mut visited);
        }
        if let Some((prefix, name)) = &self.si_unit {
            return si_millimetres(prefix, name);
        }
        Err(StepError::Unsupported(
            "the file states no length unit, so the length of its numbers is unknown".to_owned(),
        ))
    }

    /// Length unit in millimetres for a specific shape representation, honoring its own
    /// `GLOBAL_UNIT_ASSIGNED_CONTEXT` before falling back to the file-wide unit.
    pub(super) fn rep_length_unit(&self, rep_id: u64) -> Result<f64, StepError> {
        if let Some(ctx_id) = self.representation_context_id(rep_id)
            && let Some(unit_refs) = self.context_units.get(&ctx_id)
        {
            for &unit_ref in unit_refs {
                if self.conversion_units.contains_key(&unit_ref) {
                    let mut visited = BTreeSet::new();
                    return self.resolve_length_unit_id(unit_ref, &mut visited);
                }
            }
            for &unit_ref in unit_refs {
                if let Some(&mm) = self.unit_scales.get(&unit_ref) {
                    return Ok(mm);
                }
            }
        }
        self.length_unit()
    }

    /// Radians per file angle unit (`1.0` for radians, `pi/180` for degrees).
    pub(super) fn angle_scale(&self) -> f64 {
        if let Some(measure) = self.angle_conversion {
            let mut visited = BTreeSet::new();
            if let Ok(rad) = self.resolve_angle_measure(measure, &mut visited)
                && rad.is_finite()
                && rad > 0.0
            {
                return rad;
            }
        }
        1.0
    }

    /// Look up the representation-context entity referenced by a `*SHAPE_REPRESENTATION`.
    fn representation_context_id(&self, rep_id: u64) -> Option<u64> {
        let (kind, args) = self.records.get(&rep_id)?;
        if !matches!(
            kind.as_str(),
            "SHAPE_REPRESENTATION"
                | "ADVANCED_BREP_SHAPE_REPRESENTATION"
                | "MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                | "NON_MANIFOLD_SURFACE_SHAPE_REPRESENTATION"
                | "GEOMETRICALLY_BOUNDED_WIREFRAME_SHAPE_REPRESENTATION"
                | "TESSELLATED_SHAPE_REPRESENTATION"
        ) {
            return None;
        }
        let items = named(args, 2).ok()?;
        reference_of(items[1]).ok()
    }

    /// Resolve a length unit entity `#unit_id` (either `SI_UNIT` or chained `CONVERSION_BASED_UNIT`)
    /// into millimetres, refusing missing/cyclic/unknown/non-positive definitions.
    pub(super) fn resolve_length_unit_id(
        &self,
        unit_id: u64,
        visited: &mut BTreeSet<u64>,
    ) -> Result<f64, StepError> {
        if !visited.insert(unit_id) {
            return Err(StepError::Unsupported(format!(
                "cyclic unit conversion chain through #{unit_id}"
            )));
        }
        if let Some(&mm) = self.unit_scales.get(&unit_id) {
            if !(mm.is_finite() && mm > 0.0) {
                return Err(StepError::Unsupported(format!(
                    "unit #{unit_id} has non-positive or non-finite scale {mm}; a factor must be \
                     positive and finite"
                )));
            }
            return Ok(mm);
        }
        if let Some(&measure_id) = self.conversion_units.get(&unit_id) {
            return self.resolve_length_measure(measure_id, visited);
        }
        Err(StepError::Unsupported(format!(
            "the conversion factor references length unit #{unit_id}, which the file does not \
             define as a length unit"
        )))
    }

    /// Resolve a `MEASURE_WITH_UNIT` or `LENGTH_MEASURE_WITH_UNIT` into millimetres.
    fn resolve_length_measure(
        &self,
        measure: u64,
        visited: &mut BTreeSet<u64>,
    ) -> Result<f64, StepError> {
        let (value, base) = self
            .measures
            .get(&measure)
            .or_else(|| self.length_measures.get(&measure))
            .copied()
            .ok_or_else(|| {
                StepError::Unsupported(format!(
                    "CONVERSION_BASED_UNIT names measure #{measure}, which the file does not state"
                ))
            })?;
        if !(value.is_finite() && value > 0.0) {
            return Err(StepError::Unsupported(format!(
                "MEASURE_WITH_UNIT #{measure} states the conversion factor {value}, and a factor \
                 must be positive and finite"
            )));
        }
        let base_millimetres = self.resolve_length_unit_id(base, visited).map_err(|err| {
            if self.unit_scales.contains_key(&base) || self.conversion_units.contains_key(&base) {
                err
            } else {
                StepError::Unsupported(format!(
                    "the conversion factor for unit #{measure} is stated in unit #{base}, which \
                     the file does not define"
                ))
            }
        })?;
        let millimetres = value * base_millimetres;
        if !(millimetres.is_finite() && millimetres > 0.0) {
            return Err(StepError::Unsupported(format!(
                "CONVERSION_BASED_UNIT states {value} of unit #{base}, and {millimetres} \
                 millimetres is not a usable length; a factor must be positive and finite"
            )));
        }
        Ok(millimetres)
    }

    /// Resolve an angle unit entity `#unit_id` into radians.
    fn resolve_angle_unit_id(
        &self,
        unit_id: u64,
        visited: &mut BTreeSet<u64>,
    ) -> Result<f64, StepError> {
        if !visited.insert(unit_id) {
            return Err(StepError::Unsupported(format!(
                "cyclic angle unit conversion chain through #{unit_id}"
            )));
        }
        if let Some(&rad) = self.angle_unit_scales.get(&unit_id) {
            return Ok(rad);
        }
        if let Some(&measure_id) = self.angle_conversion_units.get(&unit_id) {
            return self.resolve_angle_measure(measure_id, visited);
        }
        Err(StepError::Unsupported(format!(
            "angle conversion references unit #{unit_id}, which is not a defined plane-angle unit"
        )))
    }

    /// Resolve a `PLANE_ANGLE_MEASURE_WITH_UNIT` or `MEASURE_WITH_UNIT` into radians.
    fn resolve_angle_measure(
        &self,
        measure: u64,
        visited: &mut BTreeSet<u64>,
    ) -> Result<f64, StepError> {
        let (value, base) = self.measures.get(&measure).copied().ok_or_else(|| {
            StepError::Unsupported(format!(
                "angle CONVERSION_BASED_UNIT names measure #{measure}, which the file does not state"
            ))
        })?;
        if !(value.is_finite() && value > 0.0) {
            return Err(StepError::Unsupported(format!(
                "PLANE_ANGLE_MEASURE_WITH_UNIT #{measure} states {value}; a factor must be \
                 positive and finite"
            )));
        }
        // Standard radian base may be declared as an unnumbered complex SI_UNIT or numbered entity.
        let base_rad = if self.angle_unit_scales.contains_key(&base)
            || self.angle_conversion_units.contains_key(&base)
        {
            self.resolve_angle_unit_id(base, visited)?
        } else {
            1.0
        };
        let radians = value * base_rad;
        if !(radians.is_finite() && radians > 0.0) {
            return Err(StepError::Unsupported(format!(
                "angle CONVERSION_BASED_UNIT measure #{measure} yields non-positive/non-finite \
                 radians {radians}; a factor must be positive and finite"
            )));
        }
        Ok(radians)
    }

    /// One `SI_UNIT`: records length units in millimetres and plane-angle `.RADIAN.` in radians.
    pub(super) fn si_unit_part(
        &mut self,
        number: Option<u64>,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = arguments_of(inside(arguments));
        let [prefix, name] = match items[..] {
            [prefix, name] => [prefix, name],
            _ => {
                return Err(malformed(
                    "SI_UNIT is not a prefix and a unit name".to_owned(),
                ));
            }
        };
        if name == ".RADIAN." {
            if let Some(number) = number {
                self.angle_unit_scales.insert(number, 1.0);
            }
            return Ok(());
        }
        if name == ".STERADIAN." {
            return Ok(());
        }
        let millimetres = si_millimetres(prefix, name)?;
        self.si_unit = Some((prefix.to_owned(), name.to_owned()));
        if let Some(number) = number {
            self.unit_scales.insert(number, millimetres);
        }
        Ok(())
    }

    /// A `CONVERSION_BASED_UNIT`, whose factor is a `MEASURE_WITH_UNIT` stated elsewhere.
    ///
    /// Angle unit names (`DEGREE`, `RADIAN`, etc.) are routed to `angle_conversion` even in
    /// standalone (non-complex) instances so they never overwrite the length conversion.
    pub(super) fn conversion_unit(
        &mut self,
        number: Option<u64>,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = named(arguments, 1).map_err(malformed)?;
        let unit_name = unquoted(named_item(arguments));
        let measure = reference_of(items[0]).map_err(malformed)?;
        if is_angle_unit_name(&unit_name) {
            return self.angle_conversion_unit(number, measure);
        }
        self.conversion = Some(measure);
        if let Some(number) = number {
            self.conversion_units.insert(number, measure);
        }
        Ok(())
    }

    /// Record an angle `CONVERSION_BASED_UNIT` explicitly (e.g. from a complex `PLANE_ANGLE_UNIT`).
    pub(super) fn angle_conversion_unit(
        &mut self,
        number: Option<u64>,
        measure: u64,
    ) -> Result<(), StepError> {
        self.angle_conversion = Some(measure);
        if let Some(number) = number {
            self.angle_conversion_units.insert(number, measure);
        }
        Ok(())
    }

    /// A `MEASURE_WITH_UNIT` or `PLANE_ANGLE_MEASURE_WITH_UNIT`: value and referenced base unit.
    pub(super) fn measure(
        &mut self,
        number: u64,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = arguments_of(inside(arguments));
        let [value, unit] = match items[..] {
            [value, unit] => [value, unit],
            _ => {
                return Err(malformed(
                    "MEASURE_WITH_UNIT is not a value and a unit".to_owned(),
                ));
            }
        };
        let value = measure_value_of(value).map_err(malformed)?;
        if !(value.is_finite() && value > 0.0) {
            return Err(StepError::Unsupported(format!(
                "MEASURE_WITH_UNIT #{number} states the conversion factor {value}, and a factor \
                 must be positive and finite"
            )));
        }
        let unit = reference_of(unit).map_err(malformed)?;
        self.measures.insert(number, (value, unit));
        Ok(())
    }

    /// Record unit references assigned to a `GLOBAL_UNIT_ASSIGNED_CONTEXT`.
    pub(super) fn record_context_units(
        &mut self,
        number: u64,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let trimmed = arguments.trim();
        let list = if trimmed.starts_with('(') {
            trimmed
        } else {
            return Ok(());
        };
        let unwrapped = inside(list).trim();
        let target = if unwrapped.starts_with('(') {
            unwrapped
        } else {
            list
        };
        let refs = references_of(target).map_err(malformed)?;
        self.context_units.insert(number, refs);
        Ok(())
    }
}
