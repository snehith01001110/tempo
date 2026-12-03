# Terms of sale: notes

> **DRAFT for review by a lawyer; not legal advice; not in force.**
> Written 2026-12-03 by a coding agent for the owner and counsel (M10, RL-09). These are notes
> towards terms of sale, not the terms. Claims about the law or a provider carry their source
> and whether it was read at that source; "(unverified)" means it was not.

## What is being sold

A licence to use a Mac application (Apple Silicon, macOS 26 or later), delivered as a direct
download from the owner's own website, unlocked by a signed licence file (RL-08). No physical
goods, no subscription assumed, no music included. [Price, currency, seats per licence and
whether major upgrades are paid: the owner's to decide.]

## Refunds: a simple default

- **Proposed default: a refund on request within 14 days of purchase, no reason needed.** It
  is simple to explain and to run, and it at least matches the 14-day withdrawal period that
  EU consumer law sets for distance contracts (Directive 2011/83/EU, Article 9(1); (unverified):
  the EUR-Lex text could not be loaded when this was written).
- The same directive is reported to let a seller of digital content not on a tangible medium
  end the withdrawal right once the download has begun with the buyer's express consent and
  acknowledgement (Article 16(m)) (unverified). A blanket 14-day refund makes that question
  moot in practice; counsel says whether the checkout must still collect the consent.
- A refunded licence is added to the revocation list in the next update (RL-08), so the
  licence file stops working. Nothing on the buyer's Mac is deleted.
- [Chargebacks, abuse, refunds after 14 days: the owner's policy.]

## A merchant of record

A payment provider can sell either as a **processor** (the owner is the seller, and is
responsible for sales tax, VAT, invoices and consumer rules in every buyer's country) or as a
**merchant of record** (the provider is legally the seller to the buyer and resells the owner's
product).

What a merchant of record takes on, as one provider states it (read at the source on
2026-12-03, `https://docs.lemonsqueezy.com/help/payments/merchant-of-record`): it "is
responsible for handling all payments", "including collecting sales tax", "processing refunds
and chargebacks" and "ensuring PCI compliance". The same page says that provider is no longer
accepting new sign-ups and will shut down on 31 March 2027, so it is not a candidate; it is
cited only for the definition.

Questions to put to any candidate provider (the owner chooses; `plan.md` section 8):

1. Do you act as merchant of record for software licences sold worldwide, including VAT in the
   EU and UK and sales tax in US states?
2. Do you present the EU withdrawal-right wording and collect the consent at checkout?
3. Can a successful order call a webhook, so that our server runs the licence signer and
   emails the file (`docs/release/licensing.md`, RL-08)? Or do you issue licence keys yourself,
   and in what format?
4. Fees per sale, payout schedule and currency, and what happens to refunds' fees.
5. What data you share with us about the buyer, and under which data-processing terms (feeds
   the privacy statement, `privacy-draft.md`).
6. Exit: if you shut down, how do we keep issuing licences to past buyers and handle refunds?

Candidates named in the plan's research (fees from third parties, all unverified): Lemon
Squeezy (shutting down, above), Stripe's managed payments, Polar, Paddle. None has been
contacted, and none may be contacted by an agent.

## What the terms of sale need to say (for counsel to draft)

- Who sells (the owner, or the merchant of record) and who supports the product.
- What the buyer gets: a licence under the EULA (`eula-draft.md`) for the stated major version.
- System requirements (Apple Silicon, macOS 26 or later) and that no music is included.
- The refund policy above.
- That a licence is personal and not transferable, and how a lost licence file is reissued.
- Taxes shown at checkout.
