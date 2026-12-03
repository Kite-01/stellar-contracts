#![no_std]

use soroban_sdk::{
    contractclient, contracterror, contracttype, xdr::ToXdr, Address, Bytes, BytesN, Env,
    MuxedAddress, Vec,
};

pub const MAX_FEES: u32 = 10;
pub const MAX_PATH: u32 = 4;

pub const DAY_IN_LEDGERS: u32 = 17_280;
pub const TTL_THRESHOLD: u32 = 7 * DAY_IN_LEDGERS;
pub const TTL_EXTEND_TO: u32 = 30 * DAY_IN_LEDGERS;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotOperator = 1,
    InvalidId = 2,
    InvalidAmount = 3,
    TooManyFees = 4,
    InvalidFee = 5,
    FeesExceedMinAmountOut = 6,
    InvalidSwap = 7,
    UnknownImplementation = 8,
    NotOpen = 9,
    InsufficientPayment = 10,
    NothingToRefund = 11,
    NotExpired = 12,
    RecoveryNotAllowed = 13,
    SlippageExceeded = 14,
    NothingToRecover = 15,
    InvalidCctp = 16,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fee {
    pub recipient: MuxedAddress,
    pub amount: i128,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Swap {
    pub router: Address,
    pub path: Vec<Address>,
}

/// `Option<Swap>` as an enum: soroban-sdk can't derive the test conversions for an
/// `Option` of a struct inside a struct.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SwapRoute {
    None,
    Some(Swap),
}

/// A CCTP V2 burn of the net amount after fees. Both `mint_recipient` and
/// `destination_caller` are set by the server; an empty `hook_data` burns without a hook.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cctp {
    pub token_messenger: Address,
    pub destination_domain: u32,
    pub mint_recipient: BytesN<32>,
    pub destination_caller: BytesN<32>,
    pub hook_data: Bytes,
    pub max_fee: i128,
    pub min_finality_threshold: u32,
}

/// `Option<Cctp>`, for the same reason as `SwapRoute`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum CctpLeg {
    None,
    Some(Cctp),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transfer {
    pub id: BytesN<32>,
    pub pay_in: Address,
    pub amount_in: i128,
    pub settlement_token: Address,
    pub settlement_recipient: MuxedAddress,
    pub min_amount_out: i128,
    pub fees: Vec<Fee>,
    pub refund_address: MuxedAddress,
    pub expires_at: u64,
    pub swap: SwapRoute,
    pub implementation: BytesN<32>,
    pub cctp: CctpLeg,
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Open,
    Settled,
    Refunded,
}

impl Transfer {
    pub fn needs_swap(&self) -> bool {
        self.pay_in != self.settlement_token
    }

    pub fn swap(&self) -> Option<Swap> {
        match &self.swap {
            SwapRoute::None => None,
            SwapRoute::Some(swap) => Some(swap.clone()),
        }
    }

    pub fn cctp(&self) -> Option<Cctp> {
        match &self.cctp {
            CctpLeg::None => None,
            CctpLeg::Some(cctp) => Some(cctp.clone()),
        }
    }

    pub fn total_fees(&self) -> i128 {
        self.fees.iter().map(|f| f.amount).sum()
    }

    /// The deploy salt: sha256 of the transfer's `ScVal` XDR.
    pub fn salt(&self, env: &Env) -> BytesN<32> {
        env.crypto().sha256(&self.clone().to_xdr(env)).into()
    }

    pub fn validate(&self) -> Result<(), Error> {
        if self.id.to_array() == [0; 32] {
            return Err(Error::InvalidId);
        }

        if self.amount_in <= 0 || self.min_amount_out <= 0 {
            return Err(Error::InvalidAmount);
        }

        if self.fees.len() > MAX_FEES {
            return Err(Error::TooManyFees);
        }

        let mut total: i128 = 0;
        for fee in self.fees.iter() {
            if fee.amount <= 0 {
                return Err(Error::InvalidFee);
            }
            total = total.checked_add(fee.amount).ok_or(Error::InvalidFee)?;
        }

        if total > self.min_amount_out {
            return Err(Error::FeesExceedMinAmountOut);
        }

        if self
            .cctp()
            .is_some_and(|c| c.max_fee < 0 || c.max_fee >= self.min_amount_out - total)
        {
            return Err(Error::InvalidCctp);
        }

        match (self.swap(), self.needs_swap()) {
            (None, false) => Ok(()),
            (Some(swap), true) => {
                if !(2..=MAX_PATH).contains(&swap.path.len())
                    || swap.path.first() != Some(self.pay_in.clone())
                    || swap.path.last() != Some(self.settlement_token.clone())
                {
                    return Err(Error::InvalidSwap);
                }
                Ok(())
            }
            _ => Err(Error::InvalidSwap),
        }
    }
}

/// The `kite` contract, as the factory calls it.
#[contractclient(name = "KiteClient")]
pub trait KiteInterface {
    fn settle(env: Env) -> i128;
    fn refund(env: Env) -> i128;
    fn recover(env: Env, token: Address, destination: MuxedAddress) -> i128;
    fn get_status(env: Env) -> Status;
}

#[cfg(test)]
mod vector;
