//! The receiving till: one payment from request to answer.

use crate::error::{ensure, Error, Result};
use crate::params::{Params, KEEPERS, QUORUM};
use crate::types::*;
use bhram_core::{GenesisHash, Hash32, OwnerCommit};

/// What the screen may say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Waiting for the payer, or for more keepers. Not paid.
    Waiting { votes: usize },
    /// Five keepers. Be online before `settle_by_ms` or the money goes
    /// back to the payer.
    IslandFinal { settle_by_ms: u64 },
    /// Fewer than five, the payer's bond stands behind it. A copy is
    /// possible and is paid from the bond only within its limit.
    Bonded { votes: usize, settle_by_ms: u64 },
    /// The payer signed two payments. Hand nothing over.
    Copy,
}

pub struct Till {
    genesis: GenesisHash,
    request: Request,
    payment: Option<(Lock, Roster, Spend)>,
    votes: Vec<Vote>,
    certificate: Option<Certificate>,
    bonded: bool,
    proof: Option<CopyProof>,
}

impl Till {
    /// `number` is 32 fresh random bytes for this one sale.
    pub fn new(genesis: GenesisHash, payee: OwnerCommit, number: [u8; 32]) -> Self {
        Self {
            genesis,
            request: Request {
                payee,
                number: Hash32(number),
            },
            payment: None,
            votes: Vec::new(),
            certificate: None,
            bonded: false,
            proof: None,
        }
    }
    pub fn request(&self) -> &Request {
        &self.request
    }
    pub fn payment(&self) -> Option<&Spend> {
        self.payment.as_ref().map(|p| &p.2)
    }
    /// Seats that have not voted yet, to ask again.
    pub fn missing(&self) -> Vec<u8> {
        (0..KEEPERS as u8)
            .filter(|s| !self.votes.iter().any(|v| v.seat == *s))
            .collect()
    }
    pub fn certificate(&self) -> Option<&Certificate> {
        self.certificate.as_ref()
    }
    pub fn copy_proof(&self) -> Option<&CopyProof> {
        self.proof.as_ref()
    }

    /// `lock` and `roster` must have been checked against a final block.
    pub fn receive(
        &mut self,
        check: &dyn Check,
        lock: &Lock,
        roster: &Roster,
        spend: Spend,
        now_ms: u64,
    ) -> Result<()> {
        ensure(
            spend.challenge == self.request.challenge(),
            "this payment is not for this sale",
        )?;
        ensure(
            roster.island == lock.island && roster.version == lock.roster,
            "not the keepers of this note",
        )?;
        ensure(now_ms < lock.spend_until_ms, "the note is too old")?;
        spend.verify(check, &self.genesis, lock)?;
        if let Some((_, _, old)) = &self.payment {
            return ensure(*old == spend, "this sale already has a payment");
        }
        self.payment = Some((*lock, roster.clone(), spend));
        Ok(())
    }

    /// Anything a keeper said. Junk is an error and changes nothing.
    pub fn hear(&mut self, check: &dyn Check, m: Message, now_ms: u64) -> Result<()> {
        let (lock, roster, spend) = self
            .payment
            .as_ref()
            .ok_or(Error::Rule("no payment yet"))?;
        match m {
            Message::Vote(v) => {
                ensure(
                    v.lock == lock.id && v.challenge == spend.challenge,
                    "a vote about something else",
                )?;
                if self.votes.iter().any(|o| o.seat == v.seat) {
                    return Ok(());
                }
                v.verify(check, &self.genesis, roster.key(v.seat)?)?;
                self.votes.push(*v);
                if self.certificate.is_none() && self.votes.len() >= QUORUM {
                    let c = Certificate::of(&self.votes)
                        .ok_or(Error::Rule("no certificate from these votes"))?;
                    // Too late by our clock or by most of the keepers':
                    // there may be no time left to get online.
                    ensure(
                        now_ms < lock.spend_until_ms && c.median_ms() < lock.spend_until_ms,
                        "too late for this note",
                    )?;
                    self.certificate = Some(c);
                }
                Ok(())
            }
            Message::Conflict(other) => {
                let p = CopyProof::new(spend.clone(), *other)?;
                p.verify(check, &self.genesis, lock)?;
                self.proof = Some(p);
                Ok(())
            }
            _ => Err(Error::Rule("not an answer")),
        }
    }

    /// Take the payer's bond instead of five keepers. The shop decides.
    pub fn accept_bonded(&mut self, p: &Params, now_ms: u64, last_sync_ms: u64) -> Result<()> {
        let (lock, _, _) = self
            .payment
            .as_ref()
            .ok_or(Error::Rule("no payment yet"))?;
        ensure(self.proof.is_none(), "this note was copied")?;
        ensure(!lock.bond.is_zero(), "this note has no fallback")?;
        ensure(
            now_ms < lock.bonded_until_ms,
            "too long since the note was locked; five keepers are needed",
        )?;
        ensure(
            now_ms >= last_sync_ms && now_ms - last_sync_ms <= p.fresh_ms,
            "go online first: last sync is too long ago",
        )?;
        self.bonded = true;
        Ok(())
    }

    pub fn status(&self) -> Status {
        let votes = self.votes.len();
        let settle_by_ms = self.payment.as_ref().map_or(0, |p| p.0.claim_until_ms);
        // A certificate stands even against a proven copy: with at most
        // two bad keepers the other payment cannot get one.
        if self.certificate.is_some() {
            Status::IslandFinal { settle_by_ms }
        } else if self.proof.is_some() {
            Status::Copy
        } else if self.bonded {
            Status::Bonded {
                votes,
                settle_by_ms,
            }
        } else {
            Status::Waiting { votes }
        }
    }
}
