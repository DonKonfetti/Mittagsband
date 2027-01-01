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

/// Like [`scores_for`], but the second wish counts `second`. If this is new, the further wishes
/// follow from it. Otherwise all known scores stay as they are.
pub fn scores_with_second(wishes: i64, known: &[Score], second: &Score) -> Vec<Score> {
    if known.get(1) == Some(second) {
        return scores_for(wishes, known);
    }
    let first = known.first().cloned();
    let first = first.unwrap_or_else(|| Score("1".into()));
    scores_for(wishes, &[first, second.clone()])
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scores(texts: &[&str]) -> Vec<Score> {
        let scores = texts.iter().map(|text| Score::new(text).unwrap());
        scores.collect()
    }

    #[test]
    fn a_new_second_score_decides_about_the_further_ones() {
        for (wishes, known, second, expected) in [
            (2, &[][..], "3/4", &["1", "3/4"][..]),
            (4, &[], "3/4", &["1", "3/4", "3/8", "3/16"]),
            (3, &["1"], "1", &["1", "1", "1/2"]),
            (3, &["1", "1/2", "1/5"], "1/4", &["1", "1/4", "1/8"]),
            (1, &["1", "1/2"], "1/4", &["1"]),
        ] {
            let second = Score::new(second).unwrap();
            let fitted = scores_with_second(wishes, &scores(known), &second);
            assert_eq!(fitted, scores(expected), "{wishes} {known:?} {second}");
        }
    }

    #[test]
    fn an_unchanged_second_score_keeps_all_known_ones() {
        let known = scores(&["1", "2/3", "1/5"]);
        for (wishes, expected) in [
            (1, &["1"][..]),
            (2, &["1", "2/3"]),
            (3, &["1", "2/3", "1/5"]),
            (4, &["1", "2/3", "1/5", "1/10"]),
        ] {
            // Another notation is the same value.
            for second in ["2/3", "4/6"] {
                let second = Score::new(second).unwrap();
                let fitted = scores_with_second(wishes, &known, &second);
                assert_eq!(fitted, scores(expected));
            }
        }
    }
}
