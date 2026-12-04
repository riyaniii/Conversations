#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub latitude: f64,
    pub longitude: f64,
}

impl Spot {
    pub fn text(self) -> String {
        format!("{:.5}, {:.5}", self.latitude, self.longitude)
    }

    fn is_on_earth(self) -> bool {
        self.latitude.is_finite()
            && self.longitude.is_finite()
            && (-90.0..=90.0).contains(&self.latitude)
            && (-180.0..=180.0).contains(&self.longitude)
    }
}

pub fn spot(text: &str) -> Option<Spot> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    link(text)
        .or_else(|| pair(text))
        .filter(|spot| spot.is_on_earth())
}

pub fn map_url(spot: Spot) -> String {
    let (latitude, longitude) = (spot.latitude, spot.longitude);
    format!(
        "https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map=16/{latitude}/{longitude}"
    )
}

pub fn is_short_link(text: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(text.trim()) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            matches!(
                host.as_str(),
                "goo.gl" | "maps.app.goo.gl" | "app.goo.gl" | "g.co" | "g.page"
            )
        })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Service {
    Google,
    Apple,
    OpenStreetMap,
}

fn service(url: &reqwest::Url) -> Option<Service> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if matches!(host.as_str(), "maps.apple.com" | "maps.apple") {
        return Some(Service::Apple);
    }
    if matches!(
        host.as_str(),
        "openstreetmap.org" | "www.openstreetmap.org" | "osm.org" | "www.osm.org"
    ) {
        return Some(Service::OpenStreetMap);
    }
    let (maps_host, rest) = match host.strip_prefix("maps.") {
        Some(rest) => (true, rest),
        None => (false, host.strip_prefix("www.").unwrap_or(&host)),
    };
    let tld = rest.strip_prefix("google.")?;
    let letters = |label: &str, lengths: std::ops::RangeInclusive<usize>| {
        lengths.contains(&label.len())
            && label
                .chars()
                .all(|character| character.is_ascii_alphabetic())
    };
    let tld_ok = match tld.split('.').collect::<Vec<_>>().as_slice() {
        [country] => letters(country, 2..=3),
        ["co" | "com", country] => letters(country, 2..=2),
        _ => false,
    };
    let path_ok = maps_host || url.path() == "/maps" || url.path().starts_with("/maps/");
    (tld_ok && path_ok).then_some(Service::Google)
}

fn link(text: &str) -> Option<Spot> {
    let url = reqwest::Url::parse(text).ok()?;
    if url.scheme() == "geo" {
        return geo_uri(&url);
    }
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    match service(&url)? {
        Service::Google => marked_place(text)
            .or_else(|| url.path().split_once("/@").and_then(|(_, rest)| two(rest)))
            .or_else(|| {
                query_spot(
                    &url,
                    &["q", "ll", "query", "daddr", "destination", "center"],
                )
            }),
        Service::Apple => query_spot(&url, &["ll", "q", "daddr", "sll", "coordinate"]),
        Service::OpenStreetMap => {
            query_spot(&url, &[]).or_else(|| url.fragment().and_then(openstreetmap_position))
        }
    }
}

fn geo_uri(url: &reqwest::Url) -> Option<Spot> {
    let coordinates = url.path().split(';').next().unwrap_or_default();
    let spot = two(coordinates)?;
    let asked = url
        .query_pairs()
        .find(|(key, _)| key == "q")
        .and_then(|(_, value)| pair(value.split('(').next().unwrap_or_default()));
    match asked {
        Some(asked) if spot.latitude == 0.0 && spot.longitude == 0.0 => Some(asked),
        _ => Some(spot),
    }
}

fn marked_place(text: &str) -> Option<Spot> {
    let latitude = number(between(text, "!3d", "!")?)?;
    let longitude = number(between(text, "!4d", "!")?)?;
    Some(Spot {
        latitude,
        longitude,
    })
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(start)?;
    Some(rest.split_once(end).map_or(rest, |(head, _)| head))
}

fn openstreetmap_position(fragment: &str) -> Option<Spot> {
    let (_, rest) = fragment.strip_prefix("map=")?.split_once('/')?;
    let rest = rest.split('&').next().unwrap_or(rest);
    let mut parts = rest.split('/');
    joined(parts.next()?, parts.next()?)
}

fn query_spot(url: &reqwest::Url, keys: &[&str]) -> Option<Spot> {
    let mut latitude = None;
    let mut longitude = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "mlat" => latitude = number(&value),
            "mlon" => longitude = number(&value),
            key if keys.contains(&key) => {
                if let Some(spot) = pair(&value) {
                    return Some(spot);
                }
            }
            _ => {}
        }
    }
    Some(Spot {
        latitude: latitude?,
        longitude: longitude?,
    })
}

fn two(chunk: &str) -> Option<Spot> {
    let mut parts = chunk.split(',');
    let latitude = number(parts.next()?)?;
    let longitude = number(parts.next()?)?;
    Some(Spot {
        latitude,
        longitude,
    })
}

fn pair(text: &str) -> Option<Spot> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    match tokens.as_slice() {
        [latitude, longitude] => joined(latitude.strip_suffix(',').unwrap_or(latitude), longitude),
        [single] => {
            let mut readings = single
                .char_indices()
                .filter(|(_, character)| *character == ',')
                .filter_map(|(index, _)| joined(&single[..index], &single[index + 1..]));
            let first = readings.next()?;
            readings.all(|other| other == first).then_some(first)
        }
        _ => None,
    }
}

fn joined(latitude: &str, longitude: &str) -> Option<Spot> {
    Some(Spot {
        latitude: number(latitude)?,
        longitude: number(longitude)?,
    })
}

fn number(token: &str) -> Option<f64> {
    let token = token.trim();
    match token.strip_suffix(',') {
        Some(bare) => parse(bare).or_else(|| parse(token)),
        None => parse(token),
    }
}

fn parse(token: &str) -> Option<f64> {
    if token.is_empty() {
        return None;
    }
    let negative = token.starts_with('-');
    let digits = token.strip_prefix(['-', '+']).unwrap_or(token);
    let normalized = match (digits.contains('.'), digits.contains(',')) {
        (true, true) => digits.replace('.', "").replace(',', "."),
        (false, true) => digits.replace(',', "."),
        _ => digits.to_owned(),
    };
    if normalized.is_empty()
        || normalized.matches('.').count() > 1
        || !normalized
            .chars()
            .all(|character| character.is_ascii_digit() || character == '.')
    {
        return None;
    }
    let value: f64 = normalized.parse().ok()?;
    value
        .is_finite()
        .then_some(if negative { -value } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot_of(text: &str) -> (f64, f64) {
        let spot = spot(text).unwrap_or_else(|| panic!("{text} is a location"));
        (spot.latitude, spot.longitude)
    }

    #[test]
    fn coordinates_are_read_with_a_comma_or_a_space_between_them() {
        assert_eq!(spot_of("-23.5505, -46.6333"), (-23.5505, -46.6333));
        assert_eq!(spot_of("-23.5505 -46.6333"), (-23.5505, -46.6333));
        assert_eq!(spot_of("51.5074,  -0.1278"), (51.5074, -0.1278));
        assert_eq!(spot_of(" -23.5505, -46.6333 "), (-23.5505, -46.6333));
        assert_eq!(spot_of("52.5200,13.4050"), (52.52, 13.405));
    }

    #[test]
    fn decimal_commas_are_read_when_only_one_reading_is_possible() {
        assert_eq!(spot_of("-23,5505,-46,6333"), (-23.5505, -46.6333));
        assert_eq!(spot_of("-23,5505 -46,6333"), (-23.5505, -46.6333));
        assert_eq!(spot("1.234,5, 8.765,4"), None);
        assert_eq!(spot("12,5,7"), None);
        assert_eq!(spot_of("1,2,3,4"), (1.2, 3.4));
    }

    #[test]
    fn the_pair_has_to_be_a_position_on_the_earth() {
        assert_eq!(spot("91.0, 0.0"), None);
        assert_eq!(spot("-91.0, 0.0"), None);
        assert_eq!(spot("0.0, 181.0"), None);
        assert!(spot("-0.0, -180.0").is_some());
        assert!(spot("90.0, 180.0").is_some());
        assert_eq!(spot("nan, 12.0"), None);
        assert_eq!(spot("inf, 12.0"), None);
    }

    #[test]
    fn text_that_is_no_pair_of_numbers_is_refused() {
        assert_eq!(spot(""), None);
        assert_eq!(spot("   "), None);
        assert_eq!(spot("somewhere near the office"), None);
        assert_eq!(spot("-23.5505"), None);
        assert_eq!(spot("12 34 56"), None);
        assert_eq!(spot("--23.5505, -46.6333"), None);
    }

    #[test]
    fn google_maps_links_are_read_from_the_place_markers() {
        assert_eq!(
            spot_of(
                "https://www.google.com/maps/place/Sao+Paulo/data=!4m2!3m1!1s0x0!3d-23.5505!4d-46.6333"
            ),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of("https://www.google.com/maps/@-23.5505,-46.6333,15z"),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of("https://maps.google.com/?q=-23.5505,-46.6333"),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of("https://www.google.com/maps/dir/?api=1&destination=-23.5505,-46.6333"),
            (-23.5505, -46.6333)
        );
    }

    #[test]
    fn apple_and_openstreetmap_links_are_read() {
        assert_eq!(
            spot_of("https://maps.apple.com/?ll=-23.5505,-46.6333&q=Office"),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of(
                "https://www.openstreetmap.org/?mlat=-23.5505&mlon=-46.6333#map=16/-23.55/-46.63"
            ),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of("https://www.openstreetmap.org/#map=15/-23.5505/-46.6333"),
            (-23.5505, -46.6333)
        );
        assert_eq!(spot_of("geo:-23.5505,-46.6333"), (-23.5505, -46.6333));
    }

    #[test]
    fn geo_uris_may_carry_an_altitude_parameters_and_a_query() {
        assert_eq!(spot_of("geo:-23.5505,-46.6333;u=40"), (-23.5505, -46.6333));
        assert_eq!(
            spot_of("geo:-23.5505,-46.6333,760;crs=wgs84;u=40"),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of("geo:0,0?q=-23.5505,-46.6333(Office)"),
            (-23.5505, -46.6333)
        );
        assert_eq!(spot_of("geo:0,0"), (0.0, 0.0));
        assert_eq!(spot("geo:;u=40"), None);
    }

    #[test]
    fn regional_google_hosts_are_read_only_on_their_maps_pages() {
        assert_eq!(
            spot_of("https://www.google.com.br/maps/@-23.5505,-46.6333,15z"),
            (-23.5505, -46.6333)
        );
        assert_eq!(
            spot_of("https://maps.google.co.uk/?q=51.5074,-0.1278"),
            (51.5074, -0.1278)
        );
        assert_eq!(
            spot("https://www.google.com/search?q=-23.5505,-46.6333"),
            None
        );
        assert_eq!(spot("https://google.example.net/maps?q=1,2"), None);
    }

    #[test]
    fn links_to_other_sites_are_refused() {
        assert_eq!(spot("https://example.com/?q=12,34"), None);
        assert_eq!(spot("https://example.com/@12,34,15z"), None);
        assert_eq!(spot("https://example.com/?mlat=12&mlon=34"), None);
        assert_eq!(spot("https://example.com/#map=15/12/34"), None);
        assert_eq!(spot("ftp://www.openstreetmap.org/?mlat=12&mlon=34"), None);
    }

    #[test]
    fn short_links_are_recognised_and_not_read() {
        for link in [
            "https://maps.app.goo.gl/AbCdEf123",
            "https://goo.gl/maps/AbCdEf123",
            "https://g.co/kgs/AbCdEf",
        ] {
            assert!(is_short_link(link), "{link}");
            assert_eq!(spot(link), None, "{link}");
        }
        assert!(!is_short_link(
            "https://www.google.com/maps/@-23.5505,-46.6333,15z"
        ));
        assert!(!is_short_link("-23.5505, -46.6333"));
    }

    #[test]
    fn a_link_without_a_spot_in_it_is_refused() {
        assert_eq!(spot("https://www.google.com/maps/place/Sao+Paulo"), None);
        assert_eq!(spot("https://example.com/"), None);
        assert_eq!(spot("https://www.openstreetmap.org/way/123"), None);
    }

    #[test]
    fn the_map_link_round_trips_through_the_reader() {
        let here = Spot {
            latitude: -23.5505,
            longitude: -46.6333,
        };
        assert_eq!(spot(&map_url(here)), Some(here));
        assert_eq!(here.text(), "-23.55050, -46.63330");
    }

    #[test]
    fn one_number_carries_a_sign_and_one_decimal_mark() {
        assert_eq!(number("  -12.5 "), Some(-12.5));
        assert_eq!(number("+12.5"), Some(12.5));
        assert_eq!(number("-12,5"), Some(-12.5));
        assert_eq!(number("-12.5,"), Some(-12.5));
        assert_eq!(number("12,"), Some(12.0));
        assert_eq!(number("12.5.5"), None);
        assert_eq!(number("1.234,5"), Some(1234.5));
        assert_eq!(number("1.234"), Some(1.234));
        assert_eq!(number("-"), None);
        assert_eq!(number(""), None);
        assert_eq!(number("1e3"), None);
    }
}
