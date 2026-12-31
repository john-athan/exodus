//! Axis title references with one of Origin's text options, `%(?Y,@LC)`: they name one part
//! of the first plot's column. `22852285__Static_mechanical_tests.opju` Graph1 stores
//! `%(?Y,@LC)` on a column without comments, and its preview shows nothing there.

use exodus_model::ColumnRef;

use crate::DataSource;

/// `text` with every `%(?X,@..)` and `%(?Y,@..)` it can resolve replaced by the part of
/// `x` or `y` it asks for, which may be empty. Any other reference stays as it is.
pub fn resolve_options(
    text: &str,
    x: Option<&ColumnRef>,
    y: Option<&ColumnRef>,
    data: &dyn DataSource,
) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("%(?") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = rest.find(')').and_then(|close| {
            let (axis, option) = rest[3..close].split_once(',')?;
            let column = match axis.trim() {
                "X" => x?,
                "Y" => y?,
                _ => return None,
            };
            let long = data.label(column);
            let part = match option.trim() {
                "@LL" => long.unwrap_or_default(),
                "@LG" => long.unwrap_or_else(|| column.column.clone()),
                "@LC" => data
                    .comments(column)
                    .map(|c| c.lines().next().unwrap_or("").trim().to_string())
                    .unwrap_or_default(),
                "@LU" => data.units(column).unwrap_or_default(),
                "@C" => column.column.clone(),
                _ => return None,
            };
            Some((part, close + 1))
        });
        match found {
            Some((part, used)) => {
                out.push_str(&part);
                rest = &rest[used..];
            }
            None => {
                out.push_str("%(?");
                rest = &rest[3..];
            }
        }
    }
    out.push_str(rest);
    out
}
