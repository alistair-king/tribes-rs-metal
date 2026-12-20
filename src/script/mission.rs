use super::load::body_end;
pub(super) fn group<'a>(t: &'a [&'a str], name: &str) -> Result<&'a [&'a str], String> {
    let i = t
        .windows(6)
        .position(|w| {
            w[0] == "new"
                && w[1].eq_ignore_ascii_case("SimGroup")
                && w[3].eq_ignore_ascii_case(name)
                && w[5] == "{"
        })
        .ok_or_else(|| format!("missing group {name}"))?
        + 5;
    Ok(&t[i + 1..i + body_end(&t[i..])?])
}
pub(super) fn field<'a>(t: &'a [&'a str], name: &str) -> Result<&'a str, String> {
    t.windows(3)
        .find(|w| w[0].eq_ignore_ascii_case(name) && w[1] == "=")
        .map(|w| w[2].trim_matches('"'))
        .ok_or_else(|| format!("missing mission field {name}"))
}
