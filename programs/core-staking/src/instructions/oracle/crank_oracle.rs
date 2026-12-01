use anchor_lang::{
    prelude::*,
    system_program::{transfer, Transfer},
};

use super::{in_crank_window, transfer_result_at};
use crate::{constants::*, state::TransferOracle};

#[derive(Accounts)]
pub struct CrankOracle<'info> {
    /// Anyone. Gets the reward when the crank is useful and on time.
    #[account(mut)]
    pub cranker: Signer<'info>,
    /// CHECK: only used as a seed.
    pub collection: UncheckedAccount<'info>,
    #[account(mut, seeds = [ORACLE_SEED, collection.key().as_ref()], bump = oracle.oracle_bump)]
    pub oracle: Account<'info, TransferOracle>,
    #[account(mut, seeds = [CRANK_VAULT_SEED, collection.key().as_ref()], bump = oracle.vault_bump)]
    pub crank_vault: SystemAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> CrankOracle<'info> {
    pub fn crank_oracle(&mut self) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let desired = transfer_result_at(now);
        if self.oracle.validation.transfer == desired {
            return Ok(()); // nothing to do, nothing paid
        }
        self.oracle.validation.transfer = desired;

        // Reward only a useful crank made close to the boundary, and only while the vault
        // stays rent-exempt. Otherwise the state is still fixed, just unpaid.
        let reward = self.oracle.crank_reward;
        let min = Rent::get()?.minimum_balance(0);
        let affordable = self.crank_vault.lamports().checked_sub(reward).is_some_and(|left| left >= min);
        // A brand-new cranker wallet (not the fee payer) must end up rent-exempt, or the
        // System transfer would fail; skip the payout instead so the crank never errors.
        let cranker_ok = self.cranker.lamports().saturating_add(reward) >= min;
        if in_crank_window(now) && reward > 0 && affordable && cranker_ok {
            let collection_key = self.collection.key();
            let vault_seeds: &[&[u8]] = &[CRANK_VAULT_SEED, collection_key.as_ref(), &[self.oracle.vault_bump]];
            transfer(
                CpiContext::new_with_signer(
                    System::id(),
                    Transfer { from: self.crank_vault.to_account_info(), to: self.cranker.to_account_info() },
                    &[vault_seeds],
                ),
                reward,
            )?;
        }
        Ok(())
    }
}
