use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenInterface};

use mpl_core::{
    instructions::CreateCollectionV2CpiBuilder,
    types::{Attribute, Attributes, Plugin, PluginAuthority, PluginAuthorityPair},
};

use crate::{constants::*, state::Config};

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    /// New Core collection account (fresh keypair).
    #[account(mut)]
    pub collection: Signer<'info>,
    /// CHECK: PDA with no data; it is the collection's update authority and signs Core CPIs.
    #[account(seeds = [UPDATE_AUTHORITY_SEED, collection.key().as_ref()], bump)]
    pub update_authority: UncheckedAccount<'info>,
    #[account(
        init,
        payer = admin,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [CONFIG_SEED, collection.key().as_ref()],
        bump
    )]
    pub config: Account<'info, Config>,
    #[account(
        init,
        payer = admin,
        mint::decimals = REWARD_DECIMALS,
        mint::authority = config,
        mint::token_program = token_program,
        seeds = [REWARDS_SEED, config.key().as_ref()],
        bump
    )]
    pub rewards_mint: InterfaceAccount<'info, Mint>,
    /// CHECK: address constraint
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

impl<'info> Initialize<'info> {
    pub fn initialize(
        &mut self,
        name: String,
        uri: String,
        points_per_day: u64,
        freeze_period_days: u16,
        burn_bonus: u64,
        bumps: &InitializeBumps,
    ) -> Result<()> {
        // Collection with our PDA as update authority and the counter attribute at "0".
        // Attributes is authority-managed: with authority UpdateAuthority only the PDA can change it.
        CreateCollectionV2CpiBuilder::new(&self.mpl_core_program.to_account_info())
            .collection(&self.collection.to_account_info())
            .update_authority(Some(&self.update_authority.to_account_info()))
            .payer(&self.admin.to_account_info())
            .system_program(&self.system_program.to_account_info())
            .name(name)
            .uri(uri)
            .plugins(vec![PluginAuthorityPair {
                plugin: Plugin::Attributes(Attributes {
                    attribute_list: vec![Attribute { key: KEY_TOTAL_STAKED.to_string(), value: "0".to_string() }],
                }),
                authority: Some(PluginAuthority::UpdateAuthority),
            }])
            .invoke()?; // Core does not need the update authority to sign a collection create

        self.config.set_inner(Config {
            admin: self.admin.key(),
            points_per_day,
            burn_bonus,
            freeze_period_days,
            config_bump: bumps.config,
            rewards_bump: bumps.rewards_mint,
            update_authority_bump: bumps.update_authority,
        });
        Ok(())
    }
}
