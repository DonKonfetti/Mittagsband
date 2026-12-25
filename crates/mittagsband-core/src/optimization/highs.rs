//! HiGHS linked into this program and called through its C interface.
use super::*;
use highs_sys::*;
use std::ffi::{CStr, c_char, c_int, c_void};

/// Fixed, so that repeated runs find the same allocation.
const RANDOM_SEED: HighsInt = 20261006;

/// Runs in the calling thread and needs no installation. Cancellation and time limit are
/// cooperative: HiGHS checks them between its own steps, so it may return a little late. A crash
/// inside HiGHS ends the whole program.
#[derive(Clone, Copy, Debug, Default)]
pub struct Highs;

pub fn validate_request(r: &Request) -> AnyResult<()> {
    if r.goal >= 3
        || r.model.variables < 1
        || r.model.variables > 2_000_000
        || !r.seconds.is_finite()
        || r.seconds <= 0.0
    {
        bail!("ungültiger Solverauftrag")
    }
    for goal in &r.model.goals {
        if goal.len() != r.model.variables {
            bail!("unvollständige Solverkoeffizienten")
        }
        let mut sum = 0u64;
        for &c in goal {
            if c.unsigned_abs() >= 1_000_000_000_000_000 {
                bail!("Solverkoeffizient außerhalb des sicheren Bereichs")
            }
            sum += c.unsigned_abs();
            if sum > (1 << 53) - 1 {
                bail!("Solverkoeffizientensumme außerhalb des sicheren Bereichs")
            }
        }
    }
    // Last row that used the variable: HiGHS rejects repeated terms.
    let mut last_row = vec![usize::MAX; r.model.variables];
    for (i, row) in r.model.rows.iter().chain(&r.frozen).enumerate() {
        if row.operator != "=" && row.operator != "<=" {
            bail!("unbekannter Solververgleich")
        }
        if row.bound.unsigned_abs() > (1 << 53) - 1 {
            bail!("Solvergrenze außerhalb des sicheren Bereichs")
        }
        let mut sum = 0u64;
        for t in &row.terms {
            if t.variable >= r.model.variables
                || t.coefficient.unsigned_abs() >= 1_000_000_000_000_000
            {
                bail!("ungültiger Solverterm")
            }
            if std::mem::replace(&mut last_row[t.variable], i) == i {
                bail!("doppelter Solverterm")
            }
            sum += t.coefficient.unsigned_abs();
            if sum > (1 << 53) - 1 {
                bail!("Solverzeile außerhalb des sicheren Bereichs")
            }
        }
    }
    verify_rows(&r.model, &r.frozen, &r.start)
}
/// Value of a binary variable; the solver may miss it by its tolerance.
fn binary(v: f64) -> AnyResult<bool> {
    if !v.is_finite() || (v - v.round()).abs() > 1e-7 || !(-1e-7..=1.0 + 1e-7).contains(&v) {
        bail!("nichtbinärer Wert in Solverlösung")
    }
    Ok(v.round() == 1.0)
}
/// Time limit for the solver, leaving a little of the budget for evaluating its result.
fn solver_seconds(ctx: &Context, r: &Request) -> AnyResult<f64> {
    let mut seconds = r.seconds;
    if let Some(d) = ctx.remaining() {
        let remain = d.as_secs_f64();
        seconds = seconds.min(remain - (0.2f64).min(remain * 0.05))
    }
    if seconds <= 0.0 {
        return Err(crate::context::DeadlineExceeded.into());
    }
    Ok(seconds)
}
/// Owns a HiGHS instance.
struct Instance(*mut c_void);
impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: The pointer comes from `Highs_create` and is destroyed only here.
        unsafe { Highs_destroy(self.0) }
    }
}
fn check(status: HighsInt, step: &str) -> AnyResult<()> {
    if status == STATUS_ERROR {
        bail!("HiGHS-Fehler: {step}")
    }
    Ok(())
}
impl Instance {
    fn new() -> AnyResult<Self> {
        // SAFETY: No preconditions; a null pointer is rejected.
        let instance = unsafe { Highs_create() };
        if instance.is_null() {
            bail!("HiGHS-Fehler: Instanz anlegen")
        }
        Ok(Self(instance))
    }
    fn flag(&self, name: &CStr, value: bool) -> AnyResult<()> {
        // SAFETY: The instance is valid and the name ends with a null byte.
        let status = unsafe { Highs_setBoolOptionValue(self.0, name.as_ptr(), value.into()) };
        check(status, &name.to_string_lossy())
    }
    fn integer(&self, name: &CStr, value: HighsInt) -> AnyResult<()> {
        // SAFETY: As in `flag`.
        let status = unsafe { Highs_setIntOptionValue(self.0, name.as_ptr(), value) };
        check(status, &name.to_string_lossy())
    }
    fn number(&self, name: &CStr, value: f64) -> AnyResult<()> {
        // SAFETY: As in `flag`.
        let status = unsafe { Highs_setDoubleOptionValue(self.0, name.as_ptr(), value) };
        check(status, &name.to_string_lossy())
    }
    fn text(&self, name: &CStr, value: &CStr) -> AnyResult<()> {
        // SAFETY: As in `flag`; the value ends with a null byte as well.
        let status = unsafe { Highs_setStringOptionValue(self.0, name.as_ptr(), value.as_ptr()) };
        check(status, &name.to_string_lossy())
    }
    /// Exact optima with one thread, so that repeated runs find the same allocation.
    fn configure(&self) -> AnyResult<()> {
        self.flag(c"output_flag", false)?;
        self.integer(c"threads", 1)?;
        self.text(c"parallel", c"off")?;
        self.integer(c"random_seed", RANDOM_SEED)?;
        self.number(c"mip_rel_gap", 0.0)?;
        self.number(c"mip_abs_gap", 0.0)?;
        self.number(c"mip_feasibility_tolerance", 1e-9)?;
        self.number(c"primal_feasibility_tolerance", 1e-9)?;
        self.number(c"small_matrix_value", 1e-12)
    }
    /// All values are integers below 2^53 after `validate_request`, so `f64` holds them exactly.
    fn load(&self, r: &Request) -> AnyResult<()> {
        let columns = r.model.variables;
        let cost: Vec<_> = r.model.goals[r.goal].iter().map(|&c| c as f64).collect();
        let (mut lower, mut upper) = (Vec::new(), Vec::new());
        let (mut starts, mut indices, mut values) = (vec![0], Vec::new(), Vec::new());
        for row in r.model.rows.iter().chain(&r.frozen) {
            for t in &row.terms {
                indices.push(size(t.variable)?);
                values.push(t.coefficient as f64);
            }
            starts.push(size(indices.len())?);
            let bound = row.bound as f64;
            lower.push(if row.operator == "=" {
                bound
            } else {
                f64::NEG_INFINITY
            });
            upper.push(bound);
        }
        let start: Vec<_> = r.start.iter().map(|&v| f64::from(u8::from(v))).collect();
        // SAFETY: `validate_request` has checked the number of costs, starting values and all
        // variable indices. The other lengths match the counts passed. HiGHS copies the arrays.
        unsafe {
            let status = Highs_passMip(
                self.0,
                size(columns)?,
                // HiGHS counts one more start than rows, so that number must fit as well.
                size(starts.len())? - 1,
                size(values.len())?,
                MATRIX_FORMAT_ROW_WISE,
                OBJECTIVE_SENSE_MINIMIZE,
                0.0,
                cost.as_ptr(),
                vec![0.0; columns].as_ptr(),
                vec![1.0; columns].as_ptr(),
                lower.as_ptr(),
                upper.as_ptr(),
                starts.as_ptr(),
                indices.as_ptr(),
                values.as_ptr(),
                vec![VAR_TYPE_INTEGER; columns].as_ptr(),
            );
            check(status, "Modell übergeben")?;
            let none = std::ptr::null();
            let status = Highs_setSolution(self.0, start.as_ptr(), none, none, none);
            check(status, "Startlösung übergeben")
        }
    }
    fn run(&self, ctx: &Context) -> AnyResult<()> {
        // SAFETY: HiGHS uses the callback and `ctx` only during `Highs_run`, in this thread.
        unsafe {
            let data = std::ptr::from_ref(ctx).cast_mut().cast();
            check(
                Highs_setCallback(self.0, Some(interrupt), data),
                "Abbruch einrichten",
            )?;
            for kind in [kHighsCallbackMipInterrupt, kHighsCallbackSimplexInterrupt] {
                check(Highs_startCallback(self.0, kind), "Abbruch einrichten")?;
            }
            check(Highs_run(self.0), "Berechnung")
        }
    }
    fn solution(&self, variables: usize) -> AnyResult<Solution> {
        // SAFETY: The instance is valid.
        let status = match unsafe { Highs_getModelStatus(self.0) } {
            MODEL_STATUS_OPTIMAL => "Optimal".into(),
            MODEL_STATUS_REACHED_TIME_LIMIT => "Time limit reached".into(),
            other => format!("HiGHS-Modellstatus {other}"),
        };
        let mut primal = SOLUTION_STATUS_NONE;
        // SAFETY: The name ends with a null byte; HiGHS writes a single integer.
        check(
            unsafe {
                Highs_getIntInfoValue(self.0, c"primal_solution_status".as_ptr(), &mut primal)
            },
            "Lösungsstatus lesen",
        )?;
        let feasible = primal == SOLUTION_STATUS_FEASIBLE;
        let mut values = Vec::new();
        if feasible {
            // SAFETY: The instance is valid.
            if unsafe { Highs_getNumCol(self.0) } != size(variables)? {
                bail!("Solver liefert falsche Anzahl von Spalten")
            }
            let mut columns = vec![f64::NAN; variables];
            let none = std::ptr::null_mut();
            // SAFETY: HiGHS writes one value per column; null skips the other parts.
            check(
                unsafe { Highs_getSolution(self.0, columns.as_mut_ptr(), none, none, none) },
                "Lösung lesen",
            )?;
            values = columns.into_iter().map(binary).collect::<AnyResult<_>>()?;
        }
        Ok(Solution {
            status,
            feasible,
            values,
        })
    }
}
fn size(n: usize) -> AnyResult<HighsInt> {
    HighsInt::try_from(n).context("Solvermodell ist zu groß")
}
/// Called by HiGHS between its steps. Must not panic.
unsafe extern "C" fn interrupt(
    _kind: c_int,
    _message: *const c_char,
    _out: *const HighsCallbackDataOut,
    reply: *mut HighsCallbackDataIn,
    ctx: *mut c_void,
) {
    // SAFETY: `ctx` is the context passed to `Instance::run`, which outlives the calculation.
    // HiGHS provides `reply` for the duration of the call; it may be null for other callbacks.
    unsafe {
        if let (Some(ctx), Some(reply)) = (ctx.cast::<Context>().as_ref(), reply.as_mut()) {
            reply.user_interrupt = ctx.is_cancelled().into();
        }
    }
}
impl Backend for Highs {
    fn solve(&self, ctx: &Context, r: &Request) -> AnyResult<Solution> {
        ctx.check()?;
        validate_request(r)?;
        let highs = Instance::new()?;
        // The settings come first: They silence HiGHS, which prints a banner with the first model.
        highs.configure()?;
        highs.load(r)?;
        // Loading a large model takes time, too.
        ctx.check()?;
        highs.number(c"time_limit", solver_seconds(ctx, r)?)?;
        highs.run(ctx)?;
        // Only a cancellation discards the solution: HiGHS may return shortly after the deadline.
        if ctx.is_cancelled() {
            ctx.check()?
        }
        highs.solution(r.model.variables)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_binary_values_are_accepted() {
        for (value, want) in [
            (0.0, false),
            (-0.0, false),
            (-1e-8, false),
            (1e-8, false),
            (1.0 - 1e-8, true),
            (1.0 + 1e-8, true),
        ] {
            assert_eq!(binary(value).unwrap(), want, "{value}");
        }
        for value in [
            0.5,
            2.0,
            -1.0,
            1e-6,
            1.0 - 1e-6,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert!(binary(value).is_err(), "{value}");
        }
    }
}
