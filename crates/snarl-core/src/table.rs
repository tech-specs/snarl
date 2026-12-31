// Result tables and CSV output.

use crate::signal::Series;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// Lines shown above the table.
    pub summary: Vec<String>,
    pub columns: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn to_csv(&self) -> String {
        let mut out = csv_row(self.columns.iter().copied());
        for row in &self.rows {
            out += &csv_row(row.iter().map(String::as_str));
        }
        out
    }
}

pub fn series_csv(series: &Series) -> String {
    let mut out = csv_row(["time_s", &series.label()]);
    for [time, value] in &series.points {
        out += &format!("{time},{value}\n");
    }
    out
}

fn csv_row<'a>(fields: impl IntoIterator<Item = &'a str>) -> String {
    let fields: Vec<String> = fields
        .into_iter()
        .map(|field| {
            if field.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", field.replace('"', "\"\""))
            } else {
                field.to_owned()
            }
        })
        .collect();
    fields.join(",") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_quotes_where_needed() {
        let table = Table {
            summary: vec!["not exported".into()],
            columns: vec!["a", "b"],
            rows: vec![vec!["1,5".into(), "say \"hi\"".into()]],
        };
        assert_eq!(table.to_csv(), "a,b\n\"1,5\",\"say \"\"hi\"\"\"\n");
    }

    #[test]
    fn series_csv_keeps_full_precision() {
        let series = Series::new("v".into(), "km/h".into(), vec![[0.1, 1.0 / 3.0]], 0);
        assert_eq!(
            series_csv(&series),
            "time_s,v [km/h]\n0.1,0.3333333333333333\n"
        );
    }
}
