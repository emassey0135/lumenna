//! Signing in to Google and Microsoft for their calendars, against a stand-in that answers as each does,
//! and a browser whose person says yes.

use std::sync::{Arc, Mutex};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan};
use lumenna_records::calendar_accounts::{CalendarSignIn, ComesBack};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

use super::*;
use crate::types::Change;

type Answers = Arc<Mutex<Box<dyn Fn(&Url) -> (u16, Value) + Send>>>;

/// Every address asked for since it began, with what each was asked with.
type Asked = Arc<Mutex<Vec<(Url, String)>>>;

/// A service that takes any code, and answers all else by `answers` to who has a sign-in.
async fn service(answers: impl Fn(&Url) -> (u16, Value) + Send + 'static) -> (Answers, Asked) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    online::answered_at(&address);
    let answers: Answers = Arc::new(Mutex::new(Box::new(answers)));
    let asked = Asked::default();
    let (by, noted) = (Arc::clone(&answers), Arc::clone(&asked));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (by, noted, address) = (Arc::clone(&by), Arc::clone(&noted), address.clone());
            tokio::spawn(async move {
                let mut read = String::new();
                loop {
                    let mut part = [0; 8192];
                    let count = stream.read(&mut part).await.unwrap_or_default();
                    read += &String::from_utf8_lossy(&part[..count]);
                    let long = read.lines().find_map(|line| line.strip_prefix("content-length: ")).map_or(0, |long| long.parse().unwrap());
                    if count == 0 || read.split_once("\r\n\r\n").is_some_and(|(_, body)| body.len() >= long) {
                        break;
                    }
                }
                let at = Url::parse(&format!("{address}{}", read.split(' ').nth(1).unwrap_or("/"))).unwrap();
                noted.lock().unwrap().push((at.clone(), read.clone()));
                let (status, body) = if at.path() == "/token" {
                    let access = if read.contains("grant_type=refresh_token") { "renewed" } else { "given" };
                    (200, json!({ "access_token": access, "refresh_token": "again", "expires_in": 3600 }))
                } else if read.contains("authorization: Bearer given") || read.contains("authorization: Bearer renewed") {
                    by.lock().unwrap()(&at)
                } else {
                    (401, json!({}))
                };
                let body = body.to_string();
                let _ = stream.write_all(format!("HTTP/1.1 {status} OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            });
        }
    });
    (answers, asked)
}

/// A browser whose person answers `says` of what they are asked at the address opened.
fn person(says: &'static str) -> impl Fn(String, Option<String>) {
    move |address, comes_back| {
        assert_eq!(comes_back, None, "to a port, which is the browser's to find");
        let asked = Url::parse(&address).unwrap();
        let of = |name: &str| asked.query_pairs().find(|(is, _)| is == name).map(|(_, value)| value.into_owned()).unwrap();
        assert_eq!((of("response_type"), of("code_challenge_method")), ("code".to_owned(), "S256".to_owned()));
        let back = format!("{}/?state={}&{says}", of("redirect_uri"), of("state"));
        tokio::spawn(signin::client(signin::Redirects::Refused).unwrap().get(back).send());
    }
}

fn to(service: &str) -> CalendarSignIn {
    CalendarSignIn::to(service).unwrap().agreed()
}

fn open_store() -> (tempfile::TempDir, Arc<Lumenna>) {
    let dir = tempfile::tempdir().unwrap();
    let lumenna = Lumenna::open(dir.path().to_str().unwrap()).unwrap();
    lumenna.keep_accounts_with(|| Some(vec![1; 32]));
    (dir, lumenna)
}

async fn sign_in(lumenna: &Lumenna, service: &str, says: &'static str) -> Result<Change> {
    lumenna.sign_in_calendars(to(service), Some(&person(says))).await
}

/// What is on between `from` and `to`, each as its day in UTC and title.
fn on(lumenna: &Lumenna, from: Date, to: Date) -> Vec<String> {
    let snapshot = lumenna.with(|store| {
        store.load_all_years()?;
        Ok(store.snapshot().0)
    });
    let snapshot = snapshot.unwrap();
    let mut days: Vec<(Date, String)> = Vec::new();
    for series in snapshot.series.values().filter(|series| series.deleted_at.is_none()) {
        let but = |day: Date| snapshot.exceptions.get(&(series.id, day)).map(|day| &day.action);
        for day in lumenna_core::recur::expand(series, but, &(from..=to)).unwrap() {
            days.push((day.date, format!("{} {}", day.date, day.title)));
        }
    }
    days.sort();
    days.into_iter().map(|(_, day)| day).collect()
}

/// The Monday after next, which every test's events are around.
fn monday() -> Date {
    let today = Timestamp::now().to_zoned_datetime(TimeZone::UTC).date();
    today + 14.days() - i64::from(today.weekday().to_monday_zero_offset()).days()
}

fn google(at: &Url) -> (u16, Value) {
    let (first, second) = (monday(), monday() + 7.days());
    let timed = |day: Date, hour: i8| json!({ "dateTime": format!("{day}T{hour:02}:00:00Z"), "timeZone": "UTC" });
    let second_page = at.query_pairs().any(|(name, value)| name == "pageToken" && value == "2&next");
    let body = match at.path() {
        "/users/me/calendarList" => json!({ "items": [
            { "id": "kim@example.com", "summary": "kim@example.com", "summaryOverride": "Kim", "primary": true, "selected": true, "accessRole": "owner", "timeZone": "UTC", "backgroundColor": "#0b8043" },
            { "id": "holidays#en@group.v.calendar.google.com", "summary": "Holidays", "accessRole": "reader", "timeZone": "UTC" },
            { "id": "lee@example.com", "summary": "Lee", "accessRole": "freeBusyReader", "selected": true },
        ] }),
        "/calendars/kim@example.com/events" if !second_page => json!({ "nextPageToken": "2&next", "items": [
            { "id": "s", "iCalUID": "s@google.com", "summary": "Standup", "start": timed(first, 9), "end": timed(first, 10), "hangoutLink": "https://meet.google.com/abc",
              "recurrence": ["RRULE:FREQ=DAILY;COUNT=5", format!("EXDATE;TZID=UTC:{}T090000", (first + 1.day()).strftime("%Y%m%d"))] },
            { "id": "s_3", "recurringEventId": "s", "status": "cancelled", "originalStartTime": timed(first + 2.days(), 9) },
            { "id": "s_4", "recurringEventId": "s", "iCalUID": "s@google.com", "summary": "Standup, long", "start": timed(first + 3.days(), 11), "end": timed(first + 3.days(), 12),
              "originalStartTime": timed(first + 3.days(), 9) },
        ] }),
        "/calendars/kim@example.com/events" => json!({ "items": [
            { "id": "n", "iCalUID": "n@google.com", "summary": "Not going", "start": timed(first, 13), "end": timed(first, 14), "attendees": [{ "self": true, "responseStatus": "declined" }] },
            { "id": "p", "iCalUID": "p@google.com", "start": timed(second, 13), "end": timed(second, 14) },
            { "id": "w", "iCalUID": "w@google.com", "summary": "Office", "eventType": "workingLocation", "start": { "date": first }, "end": { "date": first + 1.day() } },
        ] }),
        "/calendars/holidays%23en@group.v.calendar.google.com/events" => json!({ "items": [
            { "id": "h", "iCalUID": "h@google.com", "summary": "Holiday", "start": { "date": second }, "end": { "date": second + 1.day() } },
        ] }),
        _ => return (404, json!({})),
    };
    (200, body)
}

#[tokio::test]
async fn google_is_signed_in_to_in_the_browser_and_its_calendars_followed() {
    let (answers, asked) = service(google).await;
    let (_dir, lumenna) = open_store();
    let done = sign_in(&lumenna, "google", "code=c").await.unwrap();
    assert!(done.announcement.starts_with("Added calendars "), "{}", done.announcement);
    assert_eq!(done.notices, Vec::<String>::new());
    let (first, second) = (monday(), monday() + 7.days());
    let seen = [format!("{first} Standup"), format!("{} Standup, long", first + 3.days()), format!("{} Standup", first + 4.days()), format!("{second} Busy"), format!("{second} Holiday")];
    assert_eq!(on(&lumenna, first, second), seen);
    let snapshot = lumenna.with(|store| Ok(store.snapshot().0)).unwrap();
    let mut calendars: Vec<_> = snapshot.calendars.values().map(|one| (one.name.as_str(), one.hidden, one.color.is_some())).collect();
    calendars.sort_unstable();
    assert_eq!(calendars, [("Holidays", true, false), ("Kim", false, true)], "one put away there is hidden here");
    let account = lumenna.accounts().unwrap().remove(0);
    assert_eq!((account.service.as_str(), account.name.as_str()), ("Google", "kim@example.com"));

    // An hour later, its sign-in run out, it is renewed and read again.
    let Secret::SignIn(grant) = lumenna.account_secret(&account.id).unwrap() else { panic!("no sign-in") };
    let over = Some(lumenna_core::time::now() - SignedDuration::from_secs(1));
    lumenna.replace_account_secret(&account.id, &Secret::SignIn(signin::Grant { until: over, ..grant })).unwrap();
    lumenna.store().remove_local_value(&format!("calendar:{}", account.id)).unwrap();
    *answers.lock().unwrap() = Box::new(|at| {
        let (status, body) = google(at);
        (status, serde_json::from_str(&body.to_string().replace("Holiday\"", "Holiday moved\"")).unwrap())
    });
    asked.lock().unwrap().clear();
    assert!(lumenna.update_calendars().await.unwrap());
    assert!(on(&lumenna, second, second).contains(&format!("{second} Holiday moved")));
    let asked = asked.lock().unwrap();
    assert!(asked[0].1.contains("grant_type=refresh_token") && asked[1].1.contains("Bearer renewed"));
}

/// Signs in to `service` on a page that comes back to the app, whose person answers `says` there, or closes it.
async fn sign_in_in_the_app(lumenna: &Lumenna, comes_back: ComesBack, service: &str, scheme: &str, says: Option<&str>) -> Result<Change> {
    let page = |address: String, comes_back: Option<String>| {
        assert_eq!(comes_back.as_deref(), Some(scheme));
        let asked = Url::parse(&address).unwrap();
        let of = |name: &str| asked.query_pairs().find(|(is, _)| is == name).map(|(_, value)| value.into_owned()).unwrap();
        assert!(of("redirect_uri").starts_with(&format!("{scheme}:")));
        let stray = lumenna.came_back(Some(format!("{}?state=another&code=theirs", of("redirect_uri"))));
        assert!(stray.is_err(), "another's answer is not taken, and this one still waits");
        lumenna.came_back(says.map(|says| format!("{}?state={}&{says}", of("redirect_uri"), of("state")))).unwrap();
    };
    lumenna.sign_in_calendars(CalendarSignIn { comes_back, ..to(service) }, Some(&page)).await
}

#[tokio::test]
async fn a_sign_in_whose_page_comes_back_to_the_app_is_renewed_as_the_app_it_was_made_on() {
    for (app, scheme, client) in [
        (ComesBack::ToAnAppleApp, "com.googleusercontent.apps.1-apple", "1-apple.apps.googleusercontent.com"),
        (ComesBack::ToAnAndroidApp, lumenna_records::words::PACKAGE_ID, "1-android.apps.googleusercontent.com"),
    ] {
        renewed_as_the_app(app, scheme, client).await;
    }
}

async fn renewed_as_the_app(app: ComesBack, scheme: &str, client: &str) {
    let (_answers, asked) = service(google).await;
    let (_dir, lumenna) = open_store();
    let closed = sign_in_in_the_app(&lumenna, app, "google", scheme, None).await.unwrap();
    assert_eq!((closed.announcement.as_str(), lumenna.accounts().unwrap().len()), ("", 0), "closed, nothing is said");
    let refused = sign_in_in_the_app(&lumenna, app, "google", scheme, Some("error=access_denied")).await.unwrap_err();
    assert_eq!(refused.message(), "Google was not allowed: nothing was signed in.");
    sign_in_in_the_app(&lumenna, app, "google", scheme, Some("code=c")).await.unwrap();
    let account = lumenna.accounts().unwrap().remove(0);
    let Secret::SignIn(grant) = lumenna.account_secret(&account.id).unwrap() else { panic!("no sign-in") };
    assert_eq!(grant.client.as_deref(), Some(client));

    // As another of the person's devices has it once it is handed over, a computer or a watch: the same.
    let over = Some(lumenna_core::time::now() - SignedDuration::from_secs(1));
    lumenna.replace_account_secret(&account.id, &Secret::SignIn(signin::Grant { until: over, ..grant })).unwrap();
    let access = lumenna.account_access(&account.id, &online::Which::Google.service(ComesBack::ToAPort)).await.unwrap();
    assert_eq!(access, "renewed");
    let Secret::SignIn(renewed) = lumenna.account_secret(&account.id).unwrap() else { panic!("no sign-in") };
    assert_eq!(renewed.client.as_deref(), Some(client), "and again the next time");
    let asked = asked.lock().unwrap();
    let tokens: Vec<&String> = asked.iter().filter(|(at, _)| at.path() == "/token").map(|(_, read)| read).collect();
    assert_eq!(tokens.len(), 2);
    for read in tokens {
        assert!(read.contains(&format!("client_id={client}")) && !read.contains("client_secret"), "{read}");
    }
}

#[tokio::test]
async fn microsoft_comes_back_to_the_app_by_its_own_name_as_the_client_it_is_everywhere() {
    let (_answers, asked) = service(|_| (403, json!({}))).await;
    let (_dir, lumenna) = open_store();
    for app in [ComesBack::ToAnAppleApp, ComesBack::ToAnAndroidApp] {
        let _ = sign_in_in_the_app(&lumenna, app, "outlook", lumenna_records::words::PACKAGE_ID, Some("code=c")).await;
        let (_, token) = asked.lock().unwrap().iter().rfind(|(at, _)| at.path() == "/token").cloned().unwrap();
        assert!(token.contains("client_id=lumenna"), "{token}");
    }
}

#[test]
fn a_page_that_comes_back_to_an_app_the_system_ended_meanwhile_says_so() {
    let (_dir, lumenna) = open_store();
    assert!(lumenna.came_back(None).is_ok(), "closed, there is nothing to say");
    let lost = lumenna.came_back(Some("dev.example:/signed-in?code=c&state=s".to_owned())).unwrap_err();
    assert_eq!(lost.message(), "That sign-in was no longer under way, so nothing was added. Try again.");
}

#[tokio::test]
async fn a_sign_in_not_allowed_or_begun_again_adds_nothing() {
    let (_answers, _asked) = service(|_| (403, json!({ "error": { "errors": [{ "reason": "insufficientPermissions" }] } }))).await;
    let (_dir, lumenna) = open_store();
    let refused = sign_in(&lumenna, "google", "error=access_denied").await.unwrap_err();
    assert_eq!(refused.message(), "Google was not allowed: nothing was signed in.");
    // Let in, but not to the calendars.
    let refused = sign_in(&lumenna, "google", "code=c").await.unwrap_err();
    assert!(refused.message().contains("did not let Lumenna see your calendars"), "{refused}");
    assert!(lumenna.sign_in_calendars(to("google"), None).await.unwrap_err().message().contains("on a computer, a phone or a tablet"));
    // Left in the browser, it goes quietly once another is begun.
    let nobody = |_, _| {};
    let left = lumenna.sign_in_calendars(to("outlook"), Some(&nobody));
    let again = async {
        tokio::task::yield_now().await;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        sign_in(&lumenna, "google", "error=access_denied").await
    };
    let (left, again) = tokio::join!(left, again);
    assert_eq!((left.unwrap().announcement.as_str(), again.is_err()), ("", true));
    assert!(lumenna.accounts().unwrap().is_empty());
}

#[tokio::test]
async fn what_is_answered_in_part_or_too_often_changes_nothing() {
    let (answers, _asked) = service(google).await;
    let (_dir, lumenna) = open_store();
    sign_in(&lumenna, "google", "code=c").await.unwrap();
    let (first, second) = (monday(), monday() + 7.days());
    let had = on(&lumenna, first, second);
    for (status, says) in [(403, "cannot answer now"), (429, "cannot answer now"), (500, "cannot answer now"), (401, "sign in again")] {
        *answers.lock().unwrap() = Box::new(move |at| {
            let is_second = at.query_pairs().any(|(name, _)| name == "pageToken");
            if is_second { (status, json!({ "error": { "errors": [{ "reason": "userRateLimitExceeded" }] } })) } else { google(at) }
        });
        let why = lumenna.update_calendar("Kim").await.unwrap_err();
        assert!(why.message().contains(says), "{status}: {why}");
        assert_eq!(on(&lumenna, first, second), had);
    }
    // Nor does an event it says no time of.
    *answers.lock().unwrap() = Box::new(|at| {
        let (status, body) = google(at);
        (status, serde_json::from_str(&body.to_string().replace("\"start\"", "\"begins\"")).unwrap())
    });
    let why = lumenna.update_calendar("Kim").await.unwrap_err();
    assert!(why.message().contains("does not read"), "{why}");
    assert_eq!(on(&lumenna, first, second), had);
}

fn microsoft(at: &Url) -> (u16, Value) {
    let first = monday();
    let timed = |day: Date, hour: i8| json!({ "dateTime": format!("{day}T{hour:02}:00:00.0000000"), "timeZone": "UTC" });
    let whole = |day: Date| json!({ "dateTime": format!("{day}T00:00:00.0000000"), "timeZone": "UTC" });
    let occurrence = |day: Date| json!({ "id": format!("o{day}"), "type": "occurrence", "seriesMasterId": "m=1", "iCalUId": format!("u{day}"), "subject": "Standup", "start": timed(day, 9), "end": timed(day, 10),
        "originalStart": format!("{day}T09:00:00Z"), "originalStartTimeZone": "Greenwich Standard Time" });
    let body = match at.path() {
        "/me/calendars" => json!({ "value": [
            { "id": "AAA=", "name": "Calendar", "hexColor": "", "isDefaultCalendar": true, "owner": { "name": "Kim", "address": "kim@example.com" } },
        ] }),
        "/me/calendars/AAA=/calendarView" if at.query_pairs().any(|(name, _)| name == "$skip") => json!({ "value": [
            { "id": "e4", "type": "exception", "seriesMasterId": "m=1", "iCalUId": "u4", "subject": "Standup, long", "start": timed(first + 3.days(), 11), "end": timed(first + 3.days(), 12),
              "originalStart": format!("{}T09:00:00Z", first + 3.days()), "originalStartTimeZone": "Greenwich Standard Time" },
            { "id": "one", "type": "singleInstance", "iCalUId": "one", "subject": "Lunch", "body": { "contentType": "text", "content": "Bring cake\r\n" }, "location": { "displayName": "Cafe" },
              "start": timed(first + 5.days(), 12), "end": timed(first + 5.days(), 13), "onlineMeeting": { "joinUrl": "https://teams.example/x" } },
            { "id": "no", "type": "singleInstance", "iCalUId": "no", "subject": "Not going", "start": timed(first, 12), "end": timed(first, 13), "responseStatus": { "response": "declined" } },
            { "id": "off", "type": "singleInstance", "iCalUId": "off", "subject": "Canceled: x", "start": timed(first, 12), "end": timed(first, 13), "isCancelled": true },
            // A day of whole days moved, by the midnight of where it was made.
            { "id": "d", "type": "exception", "seriesMasterId": "days", "subject": "Leave", "isAllDay": true, "start": whole(first + 6.days()), "end": whole(first + 7.days()),
              "originalStart": format!("{}T11:00:00Z", first + 1.day()), "originalStartTimeZone": "New Zealand Standard Time" },
        ] }),
        "/me/calendars/AAA=/calendarView" => {
            let mut next = at.clone();
            next.query_pairs_mut().append_pair("$skip", "500");
            // The second day is called off, and the third moved.
            json!({ "@odata.nextLink": next.as_str(), "value": [occurrence(first), occurrence(first + 4.days())] })
        }
        "/me/events/m=1" => json!({ "id": "m=1", "type": "seriesMaster", "iCalUId": "series", "subject": "Standup", "start": timed(first, 9), "end": timed(first, 10), "originalStartTimeZone": "Greenwich Standard Time",
            "recurrence": { "pattern": { "type": "daily", "interval": 1, "month": 0, "dayOfMonth": 0, "firstDayOfWeek": "sunday", "index": "first" },
                            "range": { "type": "endDate", "startDate": first, "endDate": first + 4.days(), "numberOfOccurrences": 0 } } }),
        "/me/events/days" => json!({ "id": "days", "type": "seriesMaster", "iCalUId": "days", "subject": "Leave", "isAllDay": true, "start": whole(first + 2.days()), "end": whole(first + 3.days()),
            "originalStartTimeZone": "New Zealand Standard Time",
            "recurrence": { "pattern": { "type": "daily", "interval": 1 }, "range": { "type": "numbered", "numberOfOccurrences": 1 } } }),
        _ => return (404, json!({})),
    };
    (200, body)
}

#[tokio::test]
async fn microsofts_repeating_events_are_on_the_days_it_has_them_on() {
    let (_answers, asked) = service(microsoft).await;
    let (_dir, lumenna) = open_store();
    let done = sign_in(&lumenna, "Microsoft", "code=c").await.unwrap();
    assert_eq!(done.notices, Vec::<String>::new());
    let first = monday();
    let on = on(&lumenna, first - 30.days(), first + 30.days());
    let day = |days: i64, title: &str| format!("{} {title}", first + days.days());
    assert_eq!(on, [day(0, "Standup"), day(3, "Standup, long"), day(4, "Standup"), day(5, "Lunch"), day(6, "Leave")]);
    let snapshot = lumenna.with(|store| Ok(store.snapshot().0)).unwrap();
    let lunch = snapshot.series.values().find(|series| series.title == "Lunch").unwrap();
    assert_eq!((lunch.notes.as_str(), lunch.location.as_deref()), ("Bring cake", Some("Cafe")));
    assert_eq!(snapshot.calendars.values().next().unwrap().name, "Outlook");
    let account = lumenna.accounts().unwrap().remove(0);
    assert_eq!((account.service.as_str(), account.name.as_str()), ("Microsoft", "kim@example.com"));
    assert!(asked.lock().unwrap().iter().filter(|(at, _)| at.path().contains("calendarView")).all(|(_, asked)| asked.contains("outlook.timezone=\"UTC\"")));
}

#[tokio::test]
async fn a_sign_in_goes_to_no_other_place_a_page_names() {
    let elsewhere = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    for next in [format!("http://{}/more", elsewhere.local_addr().unwrap()), "more".to_owned()] {
        let (_answers, _asked) = service(move |at| {
            let (status, mut body) = microsoft(at);
            body["@odata.nextLink"] = next.as_str().into();
            (status, body)
        })
        .await;
        let (_dir, lumenna) = open_store();
        let why = sign_in(&lumenna, "outlook", "code=c").await.unwrap_err();
        assert!(why.message().contains("Lumenna"), "not taken for all there is: {why}");
    }
    assert!(tokio::time::timeout(std::time::Duration::from_millis(100), elsewhere.accept()).await.is_err());
}
