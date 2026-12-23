//! One transaction signed on two devices: handing it over, looking at one
//! that came, signing and sending it.
use super::*;
use bhram_wallet::joint;
use bhram_wallet::programs::{format_units, Named};

fn out(text: String, sent: Option<Payment>) -> Answer<JointOut> {
    let parts = joint::to_parts(&text).map_err(say)?.iter().map(|p| {
        let q = bhram_wallet::request::qr(p).map_err(say)?;
        Ok(Picture { size: q.len(), dark: dark_path(&q) })
    }).collect::<Answer<_>>()?;
    Ok(JointOut { text, parts, sent })
}
fn rows(list: &[Named]) -> impl Iterator<Item = (String, String)> + '_ {
    list.iter().map(|n| (n.name.clone(), n.value.clone().unwrap_or_default()))
}

impl<C: Chain> Desk<C> {
    /// For the other device: a payment of this wallet that waits for it.
    pub fn joint_text(&self, payment: &str) -> Answer<JointOut> {
        out(self.wallet.joint_text(id(payment)?).map_err(say)?, None)
    }
    /// Look at one before signing. Nothing the sender wrote is believed.
    pub fn joint_look(&self, text: &str) -> Answer<JointView> {
        let v = block_on(self.wallet.joint_view(text)).map_err(say)?;
        Ok(JointView {
            name: v.name,
            call: v.call,
            values: rows(&v.values).collect(),
            rows: rows(&v.terms).chain(rows(&v.state)).chain(rows(&v.holds)).collect(),
            promises: v.promises,
            can_change: v.can_change,
            vault: v.vault.map(|r| Micro(r.amount)),
            gets: v.gets.iter().map(|x| CallChange {
                gives: x.gives,
                amount: format_units(x.units, x.decimals),
                symbol: super::programs_side::marked(&x.symbol, x.asset.as_ref()),
                asset: x.asset.map(|i| i.to_string()),
            }).collect(),
            payer: v.payer,
            fee: Micro(v.fee),
            signers: v.signers.into_iter().map(|s| JointSigner { address: s.address, signed: s.signed, mine: s.mine }).collect(),
            complete: v.complete,
            until_ms: v.until_ms,
            expired: v.expired,
            refused: v.refused_now,
        })
    }
    /// Sign it. If nobody is missing then, it is sent from here.
    pub fn joint_sign(&mut self, text: &str) -> Answer<JointOut> {
        let text = block_on(self.wallet.joint_sign(text)).map_err(say)?;
        let sent = if block_on(self.wallet.joint_view(&text)).map_err(say)?.complete {
            Some(own_payment(&block_on(self.wallet.joint_send(&text)).map_err(say)?))
        } else {
            None
        };
        out(text, sent)
    }
}
