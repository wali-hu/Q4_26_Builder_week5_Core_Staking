use anchor_lang::{
    prelude::*,
    system_program::{transfer, Transfer},
};
use mpl_core::{
    instructions::AddCollectionExternalPluginAdapterV1CpiBuilder,
    types::{
        ExternalCheckResult, ExternalPluginAdapterInitInfo, HookableLifecycleEvent, OracleInitInfo,
        PluginAuthority, ValidationResultsOffset,
    },
};

use super::transfer_result_at;
use crate::{
    constants::*,
    errors::StakingError,
    state::{Config, ExternalResult, OracleValidationV1, TransferOracle},
};

#[derive(Accounts)]
pub struct InitOracle<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    /// CHECK: Core validates it; its key derives every PDA below.
    #[account(mut)]
    pub collection: UncheckedAccount<'info>,
    /// CHECK: PDA, the collection's update authority (adds the Oracle adapter).
    #[account(seeds = [UPDATE_AUTHORITY_SEED, collection.key().as_ref()], bump = config.update_authority_bump)]
    pub update_authority: UncheckedAccount<'info>,
    #[account(seeds = [CONFIG_SEED, collection.key().as_ref()], bump = config.config_bump, has_one = admin)]
    pub config: Account<'info, Config>,
    #[account(
        init,
        payer = admin,
        space = TransferOracle::DISCRIMINATOR.len() + TransferOracle::INIT_SPACE,
        seeds = [ORACLE_SEED, collection.key().as_ref()],
        bump
    )]
    pub oracle: Account<'info, TransferOracle>,
    /// Holds the lamports paid to crankers.
    #[account(mut, seeds = [CRANK_VAULT_SEED, collection.key().as_ref()], bump)]
    pub crank_vault: SystemAccount<'info>,
    /// CHECK: address constraint
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> InitOracle<'info> {
    pub fn init_oracle(&mut self, crank_reward: u64, vault_funding: u64, bumps: &InitOracleBumps) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;

        // Start in the right state for the current hour, so no crank is needed right away.
        self.oracle.set_inner(TransferOracle {
            validation: OracleValidationV1 {
                tag: ORACLE_VALIDATION_V1,
                create: ExternalResult::Pass,
                transfer: transfer_result_at(now),
                burn: ExternalResult::Pass,
                update: ExternalResult::Pass,
            },
            crank_reward,
            oracle_bump: bumps.oracle,
            vault_bump: bumps.crank_vault,
        });

        // A new System account below the rent-exempt minimum would be refused by the runtime.
        let min = Rent::get()?.minimum_balance(0);
        require!(vault_funding == 0 || vault_funding >= min, StakingError::VaultFundingBelowRent);
        if vault_funding > 0 {
            transfer(
                CpiContext::new(
                    System::id(),
                    Transfer { from: self.admin.to_account_info(), to: self.crank_vault.to_account_info() },
                ),
                vault_funding,
            )?;
        }

        // Oracle adapter on the collection: checks only Transfer, may only reject.
        // Core reads the oracle account at offset 8 (Anchor discriminator) on every transfer.
        let collection_key = self.collection.key();
        let ua_seeds: &[&[u8]] = &[UPDATE_AUTHORITY_SEED, collection_key.as_ref(), &[self.config.update_authority_bump]];
        AddCollectionExternalPluginAdapterV1CpiBuilder::new(&self.mpl_core_program.to_account_info())
            .collection(&self.collection.to_account_info())
            .payer(&self.admin.to_account_info())
            .authority(Some(&self.update_authority.to_account_info()))
            .system_program(&self.system_program.to_account_info())
            .init_info(ExternalPluginAdapterInitInfo::Oracle(OracleInitInfo {
                base_address: self.oracle.key(),
                init_plugin_authority: Some(PluginAuthority::UpdateAuthority),
                lifecycle_checks: vec![(HookableLifecycleEvent::Transfer, ExternalCheckResult { flags: CAN_REJECT })],
                base_address_config: None,
                results_offset: Some(ValidationResultsOffset::Anchor),
            }))
            .invoke_signed(&[ua_seeds])?;
        Ok(())
    }
}
