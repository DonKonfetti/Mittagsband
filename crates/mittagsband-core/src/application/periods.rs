//! Rules for creating and changing periods beyond the validation of a single record.
use super::Error;
use crate::{
    context::Context,
    domain::Score,
    model::{self, Dataset, Period},
    validation::PeriodField,
};
use anyhow::Result;

/// Latest school year before `year`, from which students can be taken over.
pub fn previous_school_year(data: &Dataset, year: i16) -> Option<i16> {
    let years = data.school_years.iter().map(|y| y.start_year);
    years.filter(|y| *y < year).max()
}

/// Fit the scores to the number of wishes: every further wish counts half as much. Known scores
/// stay as they are, however many there are.
pub fn scores_for(wishes: i64, known: &[Score]) -> Vec<Score> {
    let wishes = usize::try_from(wishes).unwrap_or(0);
    // A mistyped number must not create endless fractions; checking the period reports it.
    let wishes = wishes.min(known.len().max(20));
    let two = Score("2".into()).rat();
    let mut scores: Vec<_> = known.iter().take(wishes).cloned().collect();
    while scores.len() < wishes {
        let next = match scores.last().map(Score::try_rat) {
            Some(Ok(last)) => Score::from_rat(&(last / two.clone())),
            _ => Score("1".into()),
        };
        scores.push(next);
    }
    scores
}

/// Check the fields of a period and that it does not overlap with another one.
pub fn check_period(ctx: &Context, data: &Dataset, period: &Period) -> Result<()> {
    if let Some((field, message)) = model::period_field_issues(ctx, period)?.first() {
        let field = match field {
            PeriodField::Name => "name",
            PeriodField::Start => "start",
            PeriodField::End => "end",
            PeriodField::WishLimit => "max_wishes",
            PeriodField::Scores => "scores",
        };
        return Err(Error::new("invalid", message).at(field).into());
    }
    let mut others = data.periods.iter().filter(|p| p.id != period.id);
    if let Some(other) = others.find(|p| p.start <= period.end && period.start <= p.end) {
        let message = format!(
            "Überschneidet sich mit „{}“ ({} bis {}).",
            other.name, other.start, other.end
        );
        return Err(Error::new("invalid", &message).at("start").into());
    }
    Ok(())
}
