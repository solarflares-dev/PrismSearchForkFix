use std::fmt::Write;

type Detector = fn(&str) -> Option<String>;

const DETECTORS: &[Detector] = &[color, timer, conversion, calculator];

pub fn render(query: &str) -> Option<String> {
    let query = query.trim();
    if query.len() > 256 {
        return None;
    }
    DETECTORS.iter().find_map(|detect| detect(query))
}

fn card(title: &str, content: &str) -> String {
    format!(
        "<section class=\"rich-card\"><p class=\"rich-kicker\">Rich Result</p><h2>{title}</h2>{content}</section>"
    )
}

fn color(query: &str) -> Option<String> {
    let lower = query.to_ascii_lowercase();
    let value = if lower == "color picker" || lower == "colour picker" {
        "#000000".to_owned()
    } else {
        let hex = lower
            .strip_prefix("color ")
            .or_else(|| lower.strip_prefix("colour "))
            .unwrap_or(&lower)
            .trim();
        let digits = hex.strip_prefix('#')?;
        if !digits.bytes().all(|ch| ch.is_ascii_hexdigit()) {
            return None;
        }
        match digits.len() {
            3 => format!(
                "#{}",
                digits.chars().flat_map(|ch| [ch, ch]).collect::<String>()
            ),
            6 => hex.to_owned(),
            _ => return None,
        }
    };
    Some(card(
        "Color picker",
        &format!(
            "<div data-rich-color><label>Choose color <input type=\"color\" value=\"{value}\"></label><label>Hex <input data-color-hex value=\"{value}\" maxlength=\"7\" spellcheck=\"false\"></label><p class=\"rich-value\">{value}</p><p data-color-rgb></p><p role=\"status\" data-color-status></p></div>"
        ),
    ))
}

fn timer(query: &str) -> Option<String> {
    let lower = query.to_ascii_lowercase();
    let mut parts = lower.split_whitespace();
    if parts.next()? != "timer" {
        return None;
    }
    let number = parts.next()?.parse::<u64>().ok()?;
    let multiplier = match parts.next()? {
        "s" | "sec" | "secs" | "second" | "seconds" => 1,
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    let seconds = number.checked_mul(multiplier)?;
    if !(1..=604_800).contains(&seconds) {
        return None;
    }
    Some(card(
        "Timer",
        &format!(
            "<div data-rich-timer=\"{seconds}\"><label>Duration (seconds) <input data-timer-duration type=\"number\" min=\"1\" max=\"604800\" step=\"1\" value=\"{seconds}\"></label><p class=\"rich-value\" aria-live=\"off\">{}</p><p role=\"status\" data-timer-status></p><div class=\"rich-actions\"><button type=\"button\" data-timer-start>Start</button><button type=\"button\" data-timer-pause>Pause</button><button type=\"button\" data-timer-reset>Reset</button></div></div>",
            timer_display(seconds)
        ),
    ))
}

fn timer_display(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dimension {
    Length,
    Weight,
    Time,
    Temperature,
}

fn unit(name: &str) -> Option<(Dimension, f64, f64)> {
    let (dimension, scale, offset) = match name {
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => {
            (Dimension::Length, 0.001, 0.0)
        }
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => {
            (Dimension::Length, 0.01, 0.0)
        }
        "m" | "meter" | "meters" | "metre" | "metres" => (Dimension::Length, 1.0, 0.0),
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
            (Dimension::Length, 1000.0, 0.0)
        }
        "in" | "inch" | "inches" => (Dimension::Length, 0.0254, 0.0),
        "ft" | "foot" | "feet" => (Dimension::Length, 0.3048, 0.0),
        "yd" | "yard" | "yards" => (Dimension::Length, 0.9144, 0.0),
        "mi" | "mile" | "miles" => (Dimension::Length, 1609.344, 0.0),
        "mg" => (Dimension::Weight, 0.000_001, 0.0),
        "g" | "gram" | "grams" => (Dimension::Weight, 0.001, 0.0),
        "kg" | "kilogram" | "kilograms" => (Dimension::Weight, 1.0, 0.0),
        "oz" | "ounce" | "ounces" => (Dimension::Weight, 0.028_349_523_125, 0.0),
        "lb" | "lbs" | "pound" | "pounds" => (Dimension::Weight, 0.453_592_37, 0.0),
        "s" | "sec" | "second" | "seconds" => (Dimension::Time, 1.0, 0.0),
        "min" | "minute" | "minutes" => (Dimension::Time, 60.0, 0.0),
        "h" | "hr" | "hour" | "hours" => (Dimension::Time, 3600.0, 0.0),
        "day" | "days" => (Dimension::Time, 86_400.0, 0.0),
        "c" | "celsius" | "°c" => (Dimension::Temperature, 1.0, 0.0),
        "f" | "fahrenheit" | "°f" => (Dimension::Temperature, 5.0 / 9.0, -32.0),
        "k" | "kelvin" => (Dimension::Temperature, 1.0, -273.15),
        _ => return None,
    };
    Some((dimension, scale, offset))
}

fn conversion(query: &str) -> Option<String> {
    let lower = query.to_lowercase();
    let mut parts = lower.split_whitespace();
    let first = parts.next()?;
    let first = if first == "convert" {
        parts.next()?
    } else {
        first
    };
    let difference = first == "difference" || first == "delta";
    let number = if difference { parts.next()? } else { first }
        .parse::<f64>()
        .ok()?;
    let source = parts.next()?;
    if !matches!(parts.next()?, "to" | "in") {
        return None;
    }
    let target = parts.next()?;
    if parts.next().is_some() || !number.is_finite() {
        return None;
    }
    let (source_dimension, source_scale, source_offset) = unit(source)?;
    let (target_dimension, target_scale, target_offset) = unit(target)?;
    if source_dimension != target_dimension {
        return None;
    }
    let result = if difference {
        number * source_scale / target_scale
    } else {
        (number + source_offset) * source_scale / target_scale - target_offset
    };
    if !result.is_finite() {
        return None;
    }
    let units: &[&str] = match source_dimension {
        Dimension::Length => &["mm", "cm", "m", "km", "in", "ft", "yd", "mi"],
        Dimension::Weight => &["mg", "g", "kg", "oz", "lb"],
        Dimension::Time => &["s", "min", "h", "day"],
        Dimension::Temperature => &["c", "f", "k"],
    };
    let options = |selected: &str| {
        let selected_unit = unit(selected);
        units.iter().fold(String::new(), |mut html, name| {
            let (_, scale, offset) = unit(name).expect("canonical unit");
            let selected = if Some((source_dimension, scale, offset)) == selected_unit { " selected" } else { "" };
            write!(html, "<option value=\"{name}\" data-scale=\"{scale}\" data-offset=\"{offset}\"{selected}>{name}</option>").expect("write to string");
            html
        })
    };
    Some(card(
        "Unit conversion",
        &format!(
            "<div data-rich-conversion><label>Amount <input data-conversion-amount type=\"number\" step=\"any\" value=\"{number}\"></label><label>From <select data-conversion-from>{}</select></label><label>To <select data-conversion-to>{}</select></label><label><input data-conversion-difference type=\"checkbox\" {}> Difference</label><p class=\"rich-value\">{} {target}</p><p role=\"status\" data-conversion-status></p></div>",
            options(source),
            options(target),
            if difference { "checked" } else { "" },
            format_number(result)
        ),
    ))
}

fn format_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if value.abs() < 0.000_000_000_1 || value.abs() >= 1e15 {
        return format!("{value:.10e}");
    }
    format!("{value:.10}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self
            .input
            .get(self.pos)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.pos += 1;
        }
    }
    fn take(&mut self, ch: u8) -> bool {
        self.space();
        if self.input.get(self.pos) == Some(&ch) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expression(&mut self) -> Option<f64> {
        let mut value = self.term()?;
        loop {
            if self.take(b'+') {
                value += self.term()?;
            } else if self.take(b'-') {
                value -= self.term()?;
            } else {
                return Some(value);
            }
            if !value.is_finite() {
                return None;
            }
        }
    }
    fn term(&mut self) -> Option<f64> {
        let mut value = self.factor()?;
        loop {
            if self.take(b'*') {
                value *= self.factor()?;
            } else if self.take(b'/') {
                let divisor = self.factor()?;
                if divisor == 0.0 {
                    return None;
                }
                value /= divisor;
            } else {
                return Some(value);
            }
            if !value.is_finite() {
                return None;
            }
        }
    }
    fn factor(&mut self) -> Option<f64> {
        if self.take(b'+') {
            return self.factor();
        }
        if self.take(b'-') {
            return Some(-self.factor()?);
        }
        if self.take(b'(') {
            let value = self.expression()?;
            return self.take(b')').then_some(value);
        }
        self.space();
        let start = self.pos;
        while self
            .input
            .get(self.pos)
            .is_some_and(|ch| ch.is_ascii_digit() || *ch == b'.')
        {
            self.pos += 1;
        }
        let value = std::str::from_utf8(self.input.get(start..self.pos)?)
            .ok()?
            .parse::<f64>()
            .ok()?;
        value.is_finite().then_some(value)
    }
}

fn calculator(query: &str) -> Option<String> {
    if !query
        .bytes()
        .any(|ch| matches!(ch, b'+' | b'-' | b'*' | b'/'))
    {
        return None;
    }
    let mut parser = Parser {
        input: query.as_bytes(),
        pos: 0,
    };
    let value = parser.expression()?;
    parser.space();
    if parser.pos != parser.input.len() || !value.is_finite() {
        return None;
    }
    Some(card(
        "Calculator",
        &format!(
            "<div data-rich-calculator><label>Expression <input data-calc-expression value=\"{query}\" maxlength=\"256\" inputmode=\"decimal\"></label><p class=\"rich-value\">{}</p><p role=\"status\" data-calc-status></p><div class=\"rich-keypad\">{}</div><button type=\"button\" data-calc-use>Use result</button></div>",
            format_number(value),
            [
                "7", "8", "9", "/", "4", "5", "6", "*", "1", "2", "3", "-", "0", ".", "(", ")",
                "C", "⌫", "=", "+"
            ]
            .iter()
            .fold(String::new(), |mut html, key| {
                write!(
                    html,
                    "<button type=\"button\" data-calc-key=\"{key}\">{key}</button>"
                )
                .expect("write to string");
                html
            })
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_is_bounded_and_respects_precedence() {
        assert!(render("2 + 3 * (4 - 1)").is_some_and(|html| html.contains(">11</p>")));
        for query in [
            "1 / 0",
            "1 + x",
            "1 + (2",
            "1 + 2 <script>",
            &"1+".repeat(129),
        ] {
            assert!(render(query).is_none());
        }
    }

    #[test]
    fn units_and_temperature_differences() {
        for (query, expected) in [
            ("1 km to m", "1000 m"),
            ("1 kg in g", "1000 g"),
            ("2 hours to min", "120 min"),
            ("32 f to c", "0 c"),
            ("difference 18 f to c", "10 c"),
            ("273.15 k to c", "0 c"),
        ] {
            assert!(
                render(query).is_some_and(|html| html.contains(expected)),
                "{query}"
            );
        }
        assert!(render("1 km to kg").is_none());
    }

    #[test]
    fn interactive_controls_preserve_server_values() {
        let conversion = render("difference 18 fahrenheit to celsius").unwrap();
        assert!(conversion.contains(
            "value=\"f\" data-scale=\"0.5555555555555556\" data-offset=\"-32\" selected"
        ));
        assert!(conversion.contains("data-conversion-difference type=\"checkbox\" checked"));
        assert!(conversion.contains("10 celsius"));
        let calculator = render("2 + 3").unwrap();
        assert!(calculator.contains("value=\"2 + 3\""));
        assert!(calculator.contains("data-calc-key=\"=\""));
        assert!(
            render("timer 5 min")
                .unwrap()
                .contains("data-timer-duration")
        );
        assert!(render("color #abc").unwrap().contains("data-color-hex"));
    }

    #[test]
    fn timer_color_and_unrelated_queries() {
        assert!(render("timer 5 min").is_some_and(|html| html.contains("00:05:00")));
        assert!(render("timer 0 min").is_none());
        assert!(render("color #abc").is_some_and(|html| html.contains("#aabbcc")));
        assert!(render("color picker").is_some());
        assert!(render("weather london").is_none());
        assert!(render("color #abc\" onfocus=alert(1)").is_none());
    }
}
