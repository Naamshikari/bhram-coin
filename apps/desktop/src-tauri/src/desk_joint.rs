//! One transaction signed on two devices: handing it over, looking at one
//! that came, signing and sending it.
use super::*;
use bhram_wallet::joint;

pub(super) fn out(text: String, sent: Option<Payment>) -> Answer<JointOut> {
    let parts = joint::to_parts(&text).map_err(say)?.iter().map(|p| {
        let q = bhram_wallet::request::qr(p).map_err(say)?;
        Ok(Picture { size: q.len(), dark: dark_path(&q) })
    }).collect::<Answer<_>>()?;
    Ok(JointOut { text, parts, sent })
}
impl<C: Chain> Desk<C> {
    /// For the other device: a payment of this wallet that waits for it.
    pub fn joint_text(&self, payment: &str) -> Answer<JointOut> {
        out(self.wallet.joint_text(id(payment)?).map_err(say)?, None)
    }
    /// Look at one before signing. Nothing the sender wrote is believed.
    pub fn joint_look(&self, text: &str) -> Answer<JointView> {
        let v = block_on(self.wallet.joint_view(text)).map_err(say)?;
        let wanted = v.signers.iter().any(|s| s.mine && !s.signed);
        Ok(JointView { says: v.says, complete: v.complete, wanted, expired: v.expired, refused: v.refused_now })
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
