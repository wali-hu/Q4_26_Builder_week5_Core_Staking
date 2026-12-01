use anchor_lang::prelude::*;
use mpl_core::instructions::TransferV1CpiBuilder;

use crate::{constants::*, state::TransferOracle};

#[derive(Accounts)]
pub struct TransferNft<'info> {
    #[account(mut)]
    pub owner: Signer<'info>,
    /// CHECK: Core validates the asset, its owner and its collection.
    #[account(mut)]
    pub asset: UncheckedAccount<'info>,
    /// CHECK: Core validates it (read-only in TransferV1).
    pub collection: UncheckedAccount<'info>,
    /// CHECK: any wallet.
    pub new_owner: UncheckedAccount<'info>,
    /// The Oracle account Core reads during the Transfer lifecycle check.
    #[account(seeds = [ORACLE_SEED, collection.key().as_ref()], bump = oracle.oracle_bump)]
    pub oracle: Account<'info, TransferOracle>,
    /// CHECK: address constraint
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> TransferNft<'info> {
    pub fn transfer_nft(&mut self) -> Result<()> {
        // Core runs the collection's Oracle check on Transfer and looks the oracle account
        // up among the instruction's accounts, so it goes in as a remaining account.
        TransferV1CpiBuilder::new(&self.mpl_core_program.to_account_info())
            .asset(&self.asset.to_account_info())
            .collection(Some(&self.collection.to_account_info()))
            .payer(&self.owner.to_account_info())
            .authority(Some(&self.owner.to_account_info()))
            .new_owner(&self.new_owner.to_account_info())
            .system_program(Some(&self.system_program.to_account_info()))
            .add_remaining_account(&self.oracle.to_account_info(), false, false)
            .invoke()?;
        Ok(())
    }
}
