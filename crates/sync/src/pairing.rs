//! Pairing: confirming a new device by comparing words.
//!
//! After the connection is up, **each side derives three words from a secret only the two ends
//! of that one connection share, both show them, and a person confirms on both that they
//! match.** Matching words mean nobody is in the middle: someone interposed would hold two
//! connections with two different secrets, and so two different lists of words. This is the
//! Signal safety-number and Bluetooth numeric-comparison pattern, and it needs nothing typed
//! and nothing dictated — three words compared by ear, the same on a watch as on a desktop.
//!
//! # Why short words are safe here
//!
//! Three words from the PGP lists are 24 bits. That would be weak if an attacker could try
//! many candidates offline and keep the one that matched. Two things stop that:
//!
//! - The secret comes from the TLS key exporter of the connection (RFC 5705), so each side's
//!   value is fixed by a handshake neither party controls alone.
//! - On top of it, a **commit-then-reveal** exchange of nonces: the dialler commits to its
//!   nonce before seeing the other's, and only then reveals it. Neither side — nor anyone in
//!   between — can choose its contribution after seeing the other's, so each meeting is one try at
//!   a 1 in 16,777,216 chance.
//!
//! **A try need not be seen.** The dialler knows the words before it reveals its nonce, and the
//! answerer once that comes; either can then go, so a stranger who wants the words another device
//! shows could try meeting after meeting. What holds that down is the session ([`crate::invite`]): one
//! meeting at a time, dialled or answered, each counted before any of this side's nonce is sent, and up
//! to eight seconds from one to the next unless the person here answered it. That leaves some 80 tries in
//! the ten minutes a device looks, and as many on the person's other one: about 1 in 100,000 that any
//! has the words wanted. Only a device that looks is open to it: one that waits with a code meets nobody
//! without that code.
//!
//! An answerer that takes only part of the dialler's nonce, a byte short, say, can work out 256 sets
//! of words of which one would be shown. That is counted as the whole of it is, and is worth less: the
//! words a meeting comes to are one set whatever is known of them first, as likely to be the one
//! wanted as any other's.
//!
//! # What goes across, in order
//!
//! On one stream, which the dialler opens, over a connection both ends have authenticated:
//!
//! 1. The dialler proves it has the code ([`Code::proof`]), where the other answers only its code;
//!    else an empty message. The answerer sends nothing before this, and nothing at all to one
//!    whose proof is wrong.
//! 2. The dialler's commitment to its nonce, the answerer's nonce, then the dialler's
//!    ([`dial`], [`answer`]). Both show the words.
//! 3. Each side's yes, once its own person has said the words match ([`agree`]). A no closes the
//!    connection instead.
//! 4. Each side's [`Identity`], sent only by one that has said yes **and** read the other's yes.
//!
//! The device key in an identity is public, as it is on the local network while the device syncs:
//! it goes last because nobody has a use for it sooner, and the name and platform with it.
//!
//! # The code
//!
//! A [`Code`] is a secret, not an address. The key of the session that shows it is made from it, so
//! whoever has the code can find that session and know it for the one with the code; whoever only
//! hears that key announced, or sees it dialled, cannot make the code from it, and without the code
//! no proof. The proof is made with the connection's own secret, so one recorded is good on no
//! other connection.
//!
//! # The words
//!
//! The PGP word list, which magic-wormhole also uses: two lists of 256, alternating, chosen
//! to be told apart over a poor telephone line. Here that means through a speech synthesiser
//! and on a braille display, which is the same property.

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::{Result, SyncError};
use crate::framing::{read_frame_within, write_frame};
use crate::node::short;
use crate::{SharedStore, lock};

/// Writes both devices into `devices`, through the undo history: unpairing by mistake, or
/// pairing by mistake, is the kind of thing a person wants back. A pairing whose words matched
/// and a Wear OS watch's first link to its phone both come here.
pub(crate) fn enroll(store: &SharedStore, me: &Identity, peer: &Identity) -> Result<()> {
    let now = lumenna_core::time::now();
    let device = |identity: &Identity| -> Result<lumenna_core::model::Device> {
        Ok(lumenna_core::model::Device {
            node_id: identity.node_id.parse().map_err(|_| {
                SyncError::Protocol(format!("'{}' is not a device key", short(&identity.node_id)))
            })?,
            name: identity.name.clone(),
            platform: identity.platform.clone(),
            paired_at: now,
            last_seen: now,
            schema: identity.schema,
            accounts: Vec::new(),
        })
    };
    let devices = [device(me)?, device(peer)?];
    let mut store = lock(store)?;
    let edit = lumenna_core::edit::enroll_devices(&store.snapshot().0, &devices);
    if !edit.is_empty() {
        store.apply_recorded(&edit)?;
    }
    Ok(())
}

/// How many words a person compares.
pub const WORDS: usize = 3;

/// The most a message holds before the two devices have paired: an identity, its name as long as
/// anyone would give one.
const MOST: usize = 16 * 1024;

/// How many letters a code has, and how many go together.
const LETTERS: usize = 24;
const GROUP: usize = 4;

/// How many a token has: long, since it stands in a file for as long as a device takes to be started.
const TOKEN_LETTERS: usize = 48;

/// What a code is written in. Letters alone, since a digit costs a braille display a sign before
/// it. No vowel, so that none spells a word; no `l`, which looks like a one; and no `h` or `s`,
/// which make contractions with their neighbours (`ch`, `st`) that a braille display may write as
/// one cell. A doubled letter does too (`cc`, `ff`), so none follows itself.
const ALPHABET: &[u8; 18] = b"bcdfgjkmnpqrtvwxyz";

/// What no code holds: English braille's short forms that these letters write (could, friend, good,
/// paid, quick, today, tomorrow, tonight, would, itself, your; deceive and receive by their first two
/// letters; great, myself, rejoice, together). A code typed a cell a letter on a display set to
/// contracted braille would come out as those words, in some tables in the middle of other letters
/// too.
const SHORT_FORMS: [&str; 17] =
    ["cd", "fr", "gd", "pd", "qk", "td", "tm", "tn", "wd", "xf", "yr", "dc", "rc", "grt", "myf", "rjc", "tgr"];

/// The code one device shows and the other is given: some 96 bits nobody else has, good for one
/// session. Or a token, twice as long, put on a device with nobody at it before it is first started
/// and given to another: either end of a connection that proves it has one is the person's, so there
/// are no words to compare.
#[derive(Clone, PartialEq, Eq)]
pub struct Code(String);

/// Never the code itself, which is a secret.
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Code")
    }
}

/// As shown: "bcdf-gjkm-npqr-tvwx-yzbc-dfgj".
impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (n, letter) in self.0.chars().enumerate() {
            if n > 0 && n % GROUP == 0 {
                f.write_str("-")?;
            }
            write!(f, "{letter}")?;
        }
        Ok(())
    }
}

/// What was typed for a code, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// A code.
    Code(Code),
    /// The code a build from before these shows: its session's key, whole.
    Older(iroh::EndpointId),
}

impl Code {
    /// A new one, every code there can be as likely as any other: one that will not do is thrown away
    /// whole, since changing a letter of it would make its neighbours likelier.
    ///
    /// # Errors
    ///
    /// If there is no randomness to be had.
    pub fn fresh() -> Result<Self> {
        Self::of(LETTERS)
    }

    /// A new token.
    ///
    /// # Errors
    ///
    /// If there is no randomness to be had.
    pub fn token() -> Result<Self> {
        Self::of(TOKEN_LETTERS)
    }

    /// Whether it is a token, which stands in place of the words.
    #[must_use]
    pub fn is_token(&self) -> bool {
        self.0.len() == TOKEN_LETTERS
    }

    /// What tells it from another without giving it away, to be kept once it has been used.
    #[must_use]
    pub fn fingerprint(&self) -> [u8; 32] {
        blake3::derive_key("lumenna pairing fingerprint v1", self.0.as_bytes())
    }

    fn of(length: usize) -> Result<Self> {
        loop {
            let letters = Self::letters(length)?;
            if !SHORT_FORMS.iter().any(|form| letters.contains(form)) {
                return Ok(Self(letters));
            }
        }
    }

    /// The letters of one, none twice running.
    fn letters(length: usize) -> Result<String> {
        let mut code = String::with_capacity(length);
        while code.len() < length {
            for byte in nonce()? {
                let byte = usize::from(byte);
                let letter = char::from(ALPHABET[byte % ALPHABET.len()]);
                // Past the last whole run of the alphabet, its first letters would come up more.
                let fair = byte < 256 - 256 % ALPHABET.len();
                if fair && !code.ends_with(letter) && code.len() < length {
                    code.push(letter);
                }
            }
        }
        Ok(code)
    }

    /// Reads one as typed: in either case, in groups or not, whatever stands between them.
    #[must_use]
    pub fn read(typed: &str) -> Option<Typed> {
        let bare: String = typed.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        if bare.len() == 64
            && let Ok(id) = bare.parse()
        {
            return Some(Typed::Older(id));
        }
        let reads = [LETTERS, TOKEN_LETTERS].contains(&bare.len()) && bare.bytes().all(|letter| ALPHABET.contains(&letter));
        reads.then_some(Typed::Code(Self(bare)))
    }

    /// The key of the session that shows it.
    pub(crate) fn key(&self) -> iroh::SecretKey {
        iroh::SecretKey::from_bytes(&blake3::derive_key("lumenna pairing key v1", self.0.as_bytes()))
    }

    /// What shows, on the one connection whose secret is `channel_secret`, that its sender has the
    /// code.
    pub(crate) fn proof(&self, channel_secret: &[u8; 32]) -> blake3::Hash {
        blake3::keyed_hash(&blake3::derive_key("lumenna pairing proof v1", self.0.as_bytes()), channel_secret)
    }
}

/// Which end of the connection this is. The dialler commits first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// This side opened the connection.
    Dialled,
    /// This side answered it.
    Answered,
}

/// Who a device is, as it introduces itself once both sides have confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    /// Its device key, as the 64 hex digits Iroh writes.
    pub node_id: String,
    /// What its owner calls it.
    pub name: String,
    /// What it runs: `linux`, `macos`, `windows`, `btspeak`.
    pub platform: String,
    /// The stored-format version it runs. A build from before versions sends none, which
    /// reads as zero.
    #[serde(default)]
    pub schema: u32,
}

/// The dialler's side of working out the words, commit-then-reveal: it is bound to its nonce before
/// it reads the other's.
///
/// `channel_secret` must be the same on both sides of one connection and different on any
/// other — the TLS exporter output of the connection.
///
/// `revealing` is called before any of this side's nonce is sent. From then on the answerer may know the
/// words, or all but a few bits of them if it takes only part, whether or not this ever returns.
///
/// # Errors
///
/// If the stream fails.
pub async fn dial<R, W>(reader: &mut R, writer: &mut W, channel_secret: &[u8; 32], revealing: impl FnOnce()) -> Result<Vec<String>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mine = nonce()?;
    write_frame(writer, commitment(&mine).as_bytes()).await?;
    let theirs = read_nonce(reader).await?;
    revealing();
    write_frame(writer, &mine).await?;
    Ok(words(channel_secret, &mine, &theirs))
}

/// The answerer's side of the same, once it has read what the dialler `committed` to.
///
/// From the nonce this sends, the dialler knows the words before it reveals its own, and can go
/// rather than have them shown. What an answerer lets one do that, over and over, is the caller's to
/// hold down.
///
/// # Errors
///
/// If the stream fails, or the dialler's revealed nonce does not match its commitment, which
/// only tampering produces.
pub async fn answer<R, W>(committed: &[u8], reader: &mut R, writer: &mut W, channel_secret: &[u8; 32]) -> Result<Vec<String>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mine = nonce()?;
    write_frame(writer, &mine).await?;
    let theirs = read_nonce(reader).await?;
    if commitment(&theirs).as_bytes().as_slice() != committed {
        return Err(SyncError::Protocol(
            "its nonce does not match what it committed to, which only interference \
             produces; nothing was paired"
                .to_owned(),
        ));
    }
    Ok(words(channel_secret, &theirs, &mine))
}

/// What says a person confirmed the words.
const YES: &[u8] = b"yes";

/// Tells the other side that the person here says the words match, waits for its own person's yes,
/// and only then swaps identities.
///
/// Called only once this side's person has said yes. A no is said by closing the connection, so the
/// other side reads the end of it here, and this side has sent no more than its yes.
///
/// # Errors
///
/// If the connection ends first, or what comes back is not a yes and an identity.
pub async fn agree<R, W>(reader: &mut R, writer: &mut W, me: &Identity) -> Result<Identity>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mine = said_yes(reader, writer, me).await?;
    write_frame(writer, &mine).await?;
    read_identity(reader, me).await
}

/// [`agree`], for a side that takes one device and no more: it hears who the other is, then does
/// `claim`, and only once that is done says who it is itself. The other writes this device down on
/// hearing that, so one turned away by `claim` has nothing paired on either.
///
/// # Errors
///
/// As [`agree`], and what `claim` refuses with.
pub async fn agree_once<R, W>(reader: &mut R, writer: &mut W, me: &Identity, claim: impl FnOnce() -> Result<()>) -> Result<Identity>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mine = said_yes(reader, writer, me).await?;
    let theirs = read_identity(reader, me).await?;
    claim()?;
    write_frame(writer, &mine).await?;
    Ok(theirs)
}

/// Says yes and waits for the other's, then gives what says who this device is, for the wire.
async fn said_yes<R, W>(reader: &mut R, writer: &mut W, me: &Identity) -> Result<Vec<u8>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    write_frame(writer, YES).await?;
    if read_frame_within(reader, MOST).await? != YES {
        return Err(SyncError::Protocol("something other than whether the words match".to_owned()));
    }
    let mine = serde_json::to_vec(me)
        .map_err(|e| SyncError::Local(format!("could not write who this device is: {e}")))?;
    // A name longer than the other side will read is this device's own doing.
    if mine.len() > MOST {
        return Err(SyncError::Local("this device's name is too long to pair with".to_owned()));
    }
    Ok(mine)
}

async fn read_identity<R: AsyncRead + Unpin>(reader: &mut R, me: &Identity) -> Result<Identity> {
    let theirs: Identity = serde_json::from_slice(&read_frame_within(reader, MOST).await?)
        .map_err(|e| SyncError::Protocol(format!("who it is, but it does not read: {e}")))?;
    if theirs.node_id.parse::<lumenna_core::id::NodeId>().is_err() {
        return Err(SyncError::Protocol(format!("'{}' is not a device key", short(&theirs.node_id))));
    }
    if theirs.node_id == me.node_id {
        return Err(SyncError::Local(
            "that is this device: the same store opened twice, so there is nothing to pair".to_owned(),
        ));
    }
    Ok(theirs)
}

/// The words for a connection secret and the two nonces.
#[must_use]
pub fn words(channel_secret: &[u8; 32], dialler: &[u8; 32], answerer: &[u8; 32]) -> Vec<String> {
    let mut input = Vec::with_capacity(96);
    input.extend_from_slice(channel_secret);
    input.extend_from_slice(dialler);
    input.extend_from_slice(answerer);
    let digest = blake3::derive_key("lumenna pairing words v1", &input);
    pgp_words::to_words(&digest[..WORDS]).into_iter().map(ToOwned::to_owned).collect()
}

fn commitment(nonce: &[u8; 32]) -> blake3::Hash {
    blake3::keyed_hash(blake3::hash(b"lumenna pairing commitment v1").as_bytes(), nonce)
}

fn nonce() -> Result<[u8; 32]> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| SyncError::Local(format!("no randomness available: {e}")))?;
    Ok(bytes)
}

async fn read_nonce<R: AsyncRead + Unpin>(reader: &mut R) -> Result<[u8; 32]> {
    read_frame_within(reader, 32)
        .await?
        .try_into()
        .map_err(|_| SyncError::Protocol("a nonce of the wrong length".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::read_frame;

    fn identity(name: &str) -> Identity {
        Identity { node_id: "ab".repeat(32), name: name.to_owned(), platform: "linux".to_owned(), schema: 1 }
    }

    async fn both<A, B, FA, FB>(a: A, b: B) -> (FA, FB)
    where
        A: std::future::Future<Output = FA> + Send + 'static,
        B: std::future::Future<Output = FB> + Send + 'static,
        FA: Send + 'static,
        FB: Send + 'static,
    {
        let a = tokio::spawn(a);
        let b = tokio::spawn(b);
        (a.await.unwrap(), b.await.unwrap())
    }

    /// The answerer's whole side: the commitment read, then its answer to it.
    async fn answered<R, W>(reader: &mut R, writer: &mut W, secret: &[u8; 32]) -> Result<Vec<String>>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let committed = read_frame(reader).await?;
        answer(&committed, reader, writer, secret).await
    }

    #[tokio::test]
    async fn both_ends_of_one_connection_see_the_same_three_words() {
        let (left, right) = tokio::io::duplex(1024);
        let secret = [7u8; 32];
        let (a, b) = both(
            async move {
                let (mut r, mut w) = tokio::io::split(left);
                dial(&mut r, &mut w, &secret, || ()).await.unwrap()
            },
            async move {
                let (mut r, mut w) = tokio::io::split(right);
                answered(&mut r, &mut w, &secret).await.unwrap()
            },
        )
        .await;
        assert_eq!(a, b);
        assert_eq!(a.len(), WORDS);
    }

    #[tokio::test]
    async fn someone_in_the_middle_holds_two_secrets_and_so_two_word_lists() {
        // The attacker has one connection to each side, with a different exporter secret on
        // each. Each side's words come from its own connection.
        let (left, right) = tokio::io::duplex(1024);
        let (a, b) = both(
            async move {
                let (mut r, mut w) = tokio::io::split(left);
                dial(&mut r, &mut w, &[1u8; 32], || ()).await.unwrap()
            },
            async move {
                let (mut r, mut w) = tokio::io::split(right);
                answered(&mut r, &mut w, &[2u8; 32]).await.unwrap()
            },
        )
        .await;
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn a_reveal_that_does_not_match_the_commitment_is_refused() {
        let (left, right) = tokio::io::duplex(1024);
        let cheat = async move {
            let (mut r, mut w) = tokio::io::split(left);
            write_frame(&mut w, commitment(&[1u8; 32]).as_bytes()).await.unwrap();
            let _theirs = read_frame(&mut r).await.unwrap();
            // Reveals a different nonce from the one it committed to.
            write_frame(&mut w, &[2u8; 32]).await.unwrap();
        };
        let honest = async move {
            let (mut r, mut w) = tokio::io::split(right);
            answered(&mut r, &mut w, &[0u8; 32]).await
        };
        let ((), result) = both(cheat, honest).await;
        assert!(matches!(result, Err(SyncError::Protocol(m)) if m.contains("committed")));
    }

    #[tokio::test]
    async fn a_device_says_who_it_is_only_once_the_other_side_has_said_yes_too() {
        let (left, right) = tokio::io::duplex(1024);
        let me = tokio::spawn(async move {
            let (mut r, mut w) = tokio::io::split(left);
            agree(&mut r, &mut w, &identity("laptop")).await
        });
        // The other side takes everything sent and says neither yes nor no, then goes.
        let (mut r, mut w) = tokio::io::split(right);
        assert_eq!(read_frame(&mut r).await.unwrap(), YES);
        let mut more = [0u8; 1];
        let waited = tokio::time::timeout(std::time::Duration::from_millis(200), tokio::io::AsyncReadExt::read(&mut r, &mut more)).await;
        assert!(waited.is_err(), "nothing followed the yes");
        // Nor for anything that is not a yes.
        write_frame(&mut w, b"no").await.unwrap();
        assert!(matches!(me.await.unwrap(), Err(SyncError::Protocol(_))));
        assert_eq!(tokio::io::AsyncReadExt::read(&mut r, &mut more).await.unwrap(), 0, "it ended there");
    }

    #[tokio::test]
    async fn two_yeses_exchange_identities() {
        let (left, right) = tokio::io::duplex(1024);
        let (a, b) = both(
            async move {
                let (mut r, mut w) = tokio::io::split(left);
                agree(&mut r, &mut w, &Identity { node_id: "cd".repeat(32), ..identity("laptop") }).await.unwrap()
            },
            async move {
                let (mut r, mut w) = tokio::io::split(right);
                agree(&mut r, &mut w, &identity("phone")).await.unwrap()
            },
        )
        .await;
        assert_eq!(a.name, "phone");
        assert_eq!(b.name, "laptop");
    }

    #[tokio::test]
    async fn one_turned_away_as_the_token_is_claimed_never_hears_who_the_other_is() {
        for refused in [true, false] {
            let (left, right) = tokio::io::duplex(1024);
            let (server, phone) = both(
                async move {
                    let (mut r, mut w) = tokio::io::split(left);
                    let me = Identity { node_id: "cd".repeat(32), ..identity("server") };
                    let claim = || if refused { Err(SyncError::NotPaired("spent".to_owned())) } else { Ok(()) };
                    agree_once(&mut r, &mut w, &me, claim).await
                },
                async move {
                    let (mut r, mut w) = tokio::io::split(right);
                    agree(&mut r, &mut w, &identity("phone")).await
                },
            )
            .await;
            assert_eq!((server.is_err(), phone.is_err()), (refused, refused));
        }
    }

    #[test]
    fn a_code_reads_back_however_it_is_typed_and_not_when_a_letter_is_missing() {
        let code = Code::fresh().unwrap();
        let shown = code.to_string();
        assert_eq!(shown.len(), LETTERS + LETTERS / GROUP - 1);
        for typed in [shown.clone(), shown.to_uppercase(), shown.replace('-', " "), format!(" {}\n", shown.replace('-', ""))] {
            assert_eq!(Code::read(&typed), Some(Typed::Code(code.clone())), "{typed}");
        }
        assert_eq!(Code::read(&shown[1..]), None);
        assert_eq!(Code::read("not-a-code"), None);
        assert_eq!(Code::read(""), None);
        assert_eq!(format!("{code:?}"), "Code", "a log never holds it");
    }

    #[test]
    fn a_code_is_made_of_its_own_letters_none_twice_running_and_holds_none_of_brailles_short_forms() {
        for _ in 0..500 {
            let Code(letters) = Code::fresh().unwrap();
            assert_eq!(letters.len(), LETTERS);
            assert!(letters.bytes().all(|letter| ALPHABET.contains(&letter)), "{letters}");
            assert!(letters.as_bytes().windows(2).all(|two| two[0] != two[1]), "{letters}");
            for form in ["cd", "fr", "gd", "pd", "qk", "wd", "dcv", "rcv", "grt", "rjc", "tgr"] {
                assert!(!letters.contains(form), "{letters} would be misread as contracted: {form}");
            }
        }
    }

    #[test]
    fn the_code_an_older_build_shows_is_known_for_what_it_is() {
        let id = iroh::SecretKey::generate().public();
        assert_eq!(Code::read(&id.to_string()), Some(Typed::Older(id)));
    }

    #[test]
    fn a_proof_is_good_for_one_code_on_one_connection() {
        let (code, other) = (Code::fresh().unwrap(), Code::fresh().unwrap());
        assert_ne!(code.proof(&[1; 32]), code.proof(&[2; 32]), "one recorded is no use on another connection");
        assert_ne!(code.proof(&[1; 32]), other.proof(&[1; 32]));
        assert_ne!(code.key().public(), other.key().public());
    }

    #[test]
    fn words_come_from_the_pgp_lists_and_differ_with_any_input() {
        let base = words(&[0; 32], &[1; 32], &[2; 32]);
        assert_eq!(base.len(), 3);
        assert_ne!(base, words(&[0; 32], &[1; 32], &[3; 32]));
        assert_ne!(base, words(&[0; 32], &[3; 32], &[2; 32]));
        assert_ne!(base, words(&[9; 32], &[1; 32], &[2; 32]));
        assert!(pgp_words::to_bytes(&base).is_some(), "{base:?}");
    }
}
