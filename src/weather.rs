use std::fmt::Write as _;
use std::time::Duration;

use reqwest::Client;
use serde::Deserialize;
use serde::de::DeserializeOwned;

const MAX_BODY: usize = 64 * 1024;

#[derive(Deserialize)]
struct Locations {
    results: Option<Vec<Location>>,
}

#[derive(Deserialize)]
struct Location {
    name: String,
    country: Option<String>,
    latitude: f64,
    longitude: f64,
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
    #[serde(default)]
    hourly: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    weather_code: u16,
    time: Option<String>,
    apparent_temperature: Option<f64>,
    relative_humidity_2m: Option<f64>,
    wind_speed_10m: Option<f64>,
}

fn location(query: &str) -> Option<&str> {
    let query = query.trim();
    let (first, rest) = query.split_once(char::is_whitespace)?;
    if !first.eq_ignore_ascii_case("weather") {
        return None;
    }
    let rest = rest.trim();
    let place = match rest.split_once(char::is_whitespace) {
        Some((first, rest)) if first.eq_ignore_ascii_case("in") => rest.trim(),
        _ if rest.eq_ignore_ascii_case("in") => "",
        _ => rest,
    };
    if place.is_empty() || place.len() > 300 {
        None
    } else {
        Some(place)
    }
}

async fn json<T: DeserializeOwned>(
    client: &Client,
    url: &str,
    params: &[(&str, &str)],
) -> Option<T> {
    let mut url = reqwest::Url::parse(url).ok()?;
    url.query_pairs_mut().extend_pairs(params);
    let mut response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > MAX_BODY - body.len() {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).ok()
}

async fn geocode(client: &Client, place: &str) -> Option<Location> {
    let locations: Locations = json(
        client,
        "https://geocoding-api.open-meteo.com/v1/search",
        &[("name", place), ("count", "1"), ("format", "json")],
    )
    .await?;
    let location = locations.results?.into_iter().next()?;
    if !(-90.0..=90.0).contains(&location.latitude)
        || !(-180.0..=180.0).contains(&location.longitude)
    {
        return None;
    }
    Some(location)
}

async fn lookup(client: &Client, place: &str) -> Option<(Location, Forecast)> {
    let location = geocode(client, place).await?;
    let latitude = location.latitude.to_string();
    let longitude = location.longitude.to_string();
    let forecast: Forecast = json(
        client,
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &latitude),
            ("longitude", &longitude),
            ("current", "temperature_2m,weather_code,apparent_temperature,relative_humidity_2m,wind_speed_10m"),
            ("hourly", "temperature_2m"),
            ("forecast_days", "2"),
            ("timezone", "auto"),
            ("temperature_unit", "celsius"),
        ],
    )
    .await?;
    Some((location, forecast))
}

const fn condition(code: u16) -> &'static str {
    match code {
        0 => "Clear sky",
        1..=3 => "Partly cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=67 | 80..=82 => "Rain",
        71..=77 | 85 | 86 => "Snow",
        95 | 96 | 99 => "Thunderstorm",
        _ => "Unknown conditions",
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            ch => escaped.push(ch),
        }
    }
    escaped
}

fn timestamp(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 16
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 => *byte == b':',
            _ => byte.is_ascii_digit(),
        })
        && text[5..7]
            .parse::<u8>()
            .is_ok_and(|month| (1..=12).contains(&month))
        && text[8..10]
            .parse::<u8>()
            .is_ok_and(|day| (1..=31).contains(&day))
        && text[11..13].parse::<u8>().is_ok_and(|hour| hour < 24)
        && text[14..16].parse::<u8>().is_ok_and(|minute| minute < 60)
}

fn hourly_chart(forecast: &Forecast) -> String {
    let Some(now) = forecast
        .current
        .time
        .as_deref()
        .filter(|time| timestamp(time))
    else {
        return String::new();
    };
    let Some(hourly) = &forecast.hourly else {
        return String::new();
    };
    let (Some(times), Some(temperatures)) = (
        hourly.get("time").and_then(|v| v.as_array()),
        hourly.get("temperature_2m").and_then(|v| v.as_array()),
    ) else {
        return String::new();
    };
    if times.len() != temperatures.len() || times.is_empty() {
        return String::new();
    }
    let mut points = Vec::new();
    for (time, temperature) in times.iter().zip(temperatures) {
        let (Some(time), Some(temperature)) = (time.as_str(), temperature.as_f64()) else {
            return String::new();
        };
        if !timestamp(time) || !temperature.is_finite() || !(-100.0..=100.0).contains(&temperature)
        {
            return String::new();
        }
        if points
            .last()
            .is_some_and(|(previous, _): &(&str, f64)| *previous >= time)
        {
            return String::new();
        }
        points.push((time, temperature));
    }
    let points: Vec<_> = points
        .into_iter()
        .filter(|(time, _)| *time >= now)
        .take(24)
        .collect();
    if points.len() < 2 {
        return String::new();
    }
    let min = points
        .iter()
        .map(|(_, value)| *value)
        .fold(f64::INFINITY, f64::min);
    let max = points
        .iter()
        .map(|(_, value)| *value)
        .fold(f64::NEG_INFINITY, f64::max);
    let range = (max - min).max(1.0);
    let coordinates: Vec<_> = points
        .iter()
        .enumerate()
        .map(|(i, (_, value))| {
            let x = 30.0
                + 540.0 * f64::from(u32::try_from(i).unwrap_or_default())
                    / f64::from(u32::try_from(points.len() - 1).unwrap_or(1));
            let y = 105.0 - 75.0 * (value - min) / range;
            (x, y)
        })
        .collect();
    let path = coordinates
        .iter()
        .map(|(x, y)| format!("{x:.1},{y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut chart = format!(
        r#"<section class="weather-hourly"><h3>Hourly forecast</h3><p>Temperature in °C · local time</p><svg class="weather-chart" viewBox="0 0 600 120" role="group" aria-label="Hourly temperature trend"><line class="weather-axis" x1="30" y1="110" x2="570" y2="110"/><polyline class="weather-line" points="{path}"/>"#
    );
    let mut rows = String::new();
    for ((time, value), (x, y)) in points.iter().zip(coordinates) {
        let detail = format!("{} {}: {:.1} °C", &time[..10], &time[11..], value);
        let _ = write!(
            chart,
            r#"<g class="weather-point" tabindex="0" role="button" aria-label="{detail}" data-detail="{detail}"><title>{detail}</title><line class="weather-crosshair" x1="{x:.1}" x2="{x:.1}" y1="15" y2="110"/><circle class="weather-hit" cx="{x:.1}" cy="{y:.1}" r="12"/><circle class="weather-dot" cx="{x:.1}" cy="{y:.1}" r="4"/></g>"#
        );
        let _ = write!(
            rows,
            "<tr><td>{} {}</td><td>{value:.1} °C</td></tr>",
            &time[..10],
            &time[11..]
        );
    }
    let first = points.first().map_or("", |(time, _)| &time[11..]);
    let last = points.last().map_or("", |(time, _)| &time[11..]);
    let _ = write!(
        chart,
        r#"</svg><p class="weather-range"><span>{first}–{last}</span><span>Low {min:.1} °C · High {max:.1} °C</span></p><p class="weather-detail" aria-live="polite">Hourly temperature</p><details><summary>Hourly forecast table</summary><table><thead><tr><th scope="col">Local time</th><th scope="col">Temperature</th></tr></thead><tbody>{rows}</tbody></table></details></section>"#
    );
    chart
}

fn card(place: &str, result: Option<(Location, Forecast)>) -> String {
    match result {
        Some((location, forecast)) => {
            let current = &forecast.current;
            let name = escape(&location.name);
            let country = location
                .country
                .as_deref()
                .filter(|country| !country.is_empty())
                .map_or_else(String::new, |country| format!(", {}", escape(country)));
            let icon = match current.weather_code {
                0 => "☀",
                1..=3 => "☁",
                45 | 48 => "≋",
                51..=67 | 80..=82 => "☂",
                71..=77 | 85 | 86 => "❄",
                95 | 96 | 99 => "ϟ",
                _ => "?",
            };
            let mut details = String::new();
            for (label, value, unit) in [
                ("Feels like", current.apparent_temperature, "°C"),
                ("Humidity", current.relative_humidity_2m, "%"),
                ("Wind", current.wind_speed_10m, "km/h"),
            ] {
                if let Some(value) = value.filter(|value| value.is_finite()) {
                    let _ = write!(details, "<span>{label} {value:.1} {unit}</span>");
                }
            }
            let chart = hourly_chart(&forecast);
            format!(
                r#"<section class="rich-card weather-card"><h2>Weather in {name}{country}</h2><div class="weather-current"><span class="weather-icon" aria-hidden="true">{icon}</span><p><strong>{:.1} °C</strong><br>{}</p></div><p class="weather-details">{details}</p>{chart}<p>Source: <a href="https://open-meteo.com/" rel="noreferrer">Open-Meteo</a></p></section>"#,
                current.temperature_2m,
                condition(current.weather_code)
            )
        }
        None => format!(
            r#"<section class="rich-card"><h2>Weather in {}</h2><p>Weather unavailable.</p><p>Source: <a href="https://open-meteo.com/" rel="noreferrer">Open-Meteo</a></p></section>"#,
            escape(place)
        ),
    }
}

pub async fn render(client: &Client, query: &str) -> Option<String> {
    let place = location(query)?;
    let result = tokio::time::timeout(Duration::from_secs(5), lookup(client, place))
        .await
        .ok()
        .flatten();
    Some(card(place, result))
}

pub async fn map_preview(client: &Client, place: &str) -> Option<String> {
    let location = tokio::time::timeout(Duration::from_secs(4), geocode(client, place))
        .await
        .ok()??;
    map_card(&location)
}

fn map_card(location: &Location) -> Option<String> {
    let (lat, lon) = (location.latitude, location.longitude);
    if !(-85.0..=85.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let mut url = reqwest::Url::parse("https://www.openstreetmap.org/export/embed.html").ok()?;
    let bounds = format!(
        "{},{},{},{}",
        (lon - 0.06).max(-180.0),
        lat - 0.04,
        (lon + 0.06).min(180.0),
        lat + 0.04
    );
    url.query_pairs_mut()
        .append_pair("bbox", &bounds)
        .append_pair("marker", &format!("{lat},{lon}"))
        .append_pair("layer", "mapnik");
    let mut full_map = reqwest::Url::parse("https://www.openstreetmap.org/").ok()?;
    full_map
        .query_pairs_mut()
        .append_pair("mlat", &lat.to_string())
        .append_pair("mlon", &lon.to_string());
    full_map.set_fragment(Some(&format!("map=14/{lat}/{lon}")));
    let full_map = escape(full_map.as_str());
    let name = escape(&location.name);
    let country = escape(location.country.as_deref().unwrap_or_default());
    let url = escape(url.as_str());
    Some(format!(
        r#"<section class="rich-card map-card"><p class="rich-kicker">Map preview</p><h2>{name}</h2><p class="result-host">{country}</p><iframe title="Map of {name}" loading="lazy" sandbox="allow-scripts allow-same-origin" referrerpolicy="no-referrer" src="{url}"></iframe><p class="rich-actions"><a href="{full_map}" rel="noreferrer">Open full map on OpenStreetMap</a></p><p class="result-host">Place data: Open-Meteo</p></section>"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_preview_is_sandboxed_and_uses_fixed_embed_origin() -> Result<(), &'static str> {
        let card = map_card(&Location {
            name: "<Test>".into(),
            country: None,
            latitude: 51.5,
            longitude: -0.1,
        })
        .ok_or("no map card")?;
        assert!(card.contains("https://www.openstreetmap.org/export/embed.html?"));
        assert!(card.contains("marker=51.5%2C-0.1"));
        assert!(card.contains("mlat=51.5&amp;mlon=-0.1#map=14/51.5/-0.1"));
        assert!(card.contains("&lt;Test&gt;") && !card.contains("<Test>"));
        assert!(card.contains("sandbox=") && card.contains("referrerpolicy=\"no-referrer\""));
        Ok(())
    }

    #[test]
    fn recognizes_only_named_weather_queries() {
        assert_eq!(location(" Weather in New York "), Some("New York"));
        assert_eq!(location("weather Paris"), Some("Paris"));
        for query in [
            "weather",
            "weather in",
            "weather  ",
            "the weather in Paris",
            "weathering Paris",
        ] {
            assert_eq!(location(query), None);
        }
    }

    #[test]
    fn hourly_fixture_and_malformed_data() -> Result<(), serde_json::Error> {
        let fixture = r#"{"current":{"time":"2026-12-03T10:15","temperature_2m":12.3,"weather_code":0,"apparent_temperature":10.0,"relative_humidity_2m":80,"wind_speed_10m":5},"hourly":{"time":["2026-12-03T10:00","2026-12-03T11:00","2026-12-03T12:00"],"temperature_2m":[12,13,14]}}"#;
        let forecast: Forecast = serde_json::from_str(fixture)?;
        let chart = hourly_chart(&forecast);
        assert!(chart.contains("2026-12-03 11:00: 13.0 °C"));
        assert!(!chart.contains("2026-12-03 10:00"));
        assert!(chart.contains("<table>") && chart.contains("tabindex=\"0\""));
        let malformed: Forecast =
            serde_json::from_str(&fixture.replace("[12,13,14]", "[12,null,14]"))?;
        assert_eq!(hourly_chart(&malformed), "");
        let absent: Forecast =
            serde_json::from_str(r#"{"current":{"temperature_2m":12,"weather_code":0}}"#)?;
        assert_eq!(hourly_chart(&absent), "");
        Ok(())
    }

    #[test]
    fn parses_fixtures_and_escapes_cards() -> Result<(), serde_json::Error> {
        let locations: Locations = serde_json::from_str(
            r#"{"results":[{"name":"<Paris>","country":"A&B","latitude":48.85,"longitude":2.35}]}"#,
        )?;
        let forecast: Forecast =
            serde_json::from_str(r#"{"current":{"temperature_2m":12.3,"weather_code":61}}"#)?;
        let location = locations.results.and_then(|items| items.into_iter().next());
        assert!(location.is_some());
        if let Some(location) = location {
            let html = card("ignored", Some((location, forecast)));
            assert!(html.contains("&lt;Paris&gt;, A&amp;B"));
            assert!(html.contains("12.3 °C") && html.contains("Rain"));
            assert!(!html.contains("<Paris>"));
        }
        assert!(card("<script>", None).contains("&lt;script&gt;"));
        assert!(serde_json::from_str::<Forecast>(r#"{"current":{}}"#).is_err());
        Ok(())
    }
}
