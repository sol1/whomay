# 03 — Name

Brief from the user (2026-12-16): the name must embody **who has access to
what**. Earlier register-of-record candidates (Domesday, Regesta, Keyward)
were rejected on that basis.

Checked on 2026-12-16: crates.io (`GET /api/v1/crates/<name>`), GitHub
user and org names (`gh api users/<name>`), registry RDAP for .dev/.com/.io/.org,
and a web search for product collisions on the top three. Trademark databases
(IP Australia, USPTO) were **not** checked; do that before committing.

## Shortlist

All of these are free on crates.io. "Org" lists GitHub organisation names
found free.

| Name | How it says "who has access to what" | Org | Domains free | Collisions |
|---|---|---|---|---|
| ~~Whocan~~ | Rejected 2026-12-16: **WhoCan** (whocan.cloud, by Pragmable) is a commercial AWS IAM "who can do what" query tool in private beta, with Azure and GCP on its roadmap. Same name, same space. | | | Direct collision. |
| **Whoholds** | "Who holds what." Same question shape as Whocan, different verb; holdings are what entitlements are. | `whoholds` (user) and `whoholds-project` | whoholds.dev, .io | None found. |
| **Privyto** | "Privy to": the English idiom for having access to restricted information. "Who is privy to what." | `privyto` (user), `privyto-project`, `privytohq` | privyto.dev, .org | None found for the word. Privy (privy.io) is a web3 auth and wallet company; adjacent market, worth weighing. |
| **Grantee** | The party to whom access has been granted. The legal word for "who has what". | `grantee-project`, `granteehq` | none (all registered) | None found. |
| **Whosekey** | "Whose key" opens what. | `whosekey` (user) | whosekey.dev, .io, .org | None found. Slightly awkward to say. |
| **Clearance** | Who is cleared for what. The most enterprise-recognisable word for the concept; auditors and CISOs already use it. | `clearance-project`, `clearancehq` | none (all registered) | No product of that name found in IGA. Clarity Security and Clear Skye IGA are near-names in the same category. Generic word; weak searchability. |
| **Shearline** | Lock term: the line where the pins of a lock align with the key and the cylinder turns. The exact moment a *who* matches a *what*. | `shearline-project` | shearline.dev, .io, .org | None in software. Shoreline and Spearline are near-spellings. Needs one sentence of explanation. |
| **Accesto** | "Access to", as one word. Literal, short, pronounceable. | `accesto-project`, `accestohq` | accesto.dev, .io, .org | Accesto is a Polish software development agency (accesto.com). Different market, same spelling. |
| **Keyway** | Lock term: the slot shaped so that only the matching key enters. Which key fits which lock. | `keyway-project`, `keywayhq` | none | Keyway Technologies (Malaysian SME software), KeywayEHS, and a US real-estate tech company. Too crowded. |
| **Keyholder** | Who holds the keys to what. Plain and clear. | `keyholder-project`, `keyholderhq` | none | Generic. |
| **Grantmap** | A map of grants: principal to entitlement. Descriptive, says exactly what the data is. | `grantmap` (user), `grantmap-project` | grantmap.dev, .io | None found. Bland. |
| **Whomay** | "Who may": *may* is permission, *can* is ability. Governance asks who is permitted, not who is technically able, so this is the more accurate verb. | `whomay-project`, `whomayhq`, `whomay-dev` (user `whomay` is an empty 2024 account) | whomay.dev, .io, .org; also free on npm and PyPI | None found. Nearest neighbour is WhoCan (whocan.cloud, AWS-only, private beta); same shape, opposite verb, and the contrast is a positioning line, not a liability. |
| **Adgang** | Danish and Norwegian for "access". Short, and it happens to start with "AD". | `adgang-project` | adgang.io, .org | None found. Foreign word, novelty wears off. |
| **Exousia** | Greek: the right or authority to act. | `exousia-project` | exousia.dev | Hard to pronounce (ex-oo-SEE-ah). |

Also free on crates.io but weaker: Purview (collides with Microsoft Purview,
a governance product, so rejected), Granted (collides with Common Fate's
open source AWS access tool, rejected), Entitled (negative connotation),
Admittance, Prerogative, Bitting, Lockward, Holdings, Rightsmap, Entitlemap,
Allowedto, Canaccess, Hasaccess.

Taken on crates.io and therefore dropped: Ambit, Aditus, Licet, Remit,
Wards, Warrant, Mandate, Habeas, Permit, Reach, Latitude, Ingress, Keyring,
Keylens, Cui.

## Recommendation (revised 2026-12-16, after the WhoCan collision)

1. **Whomay**: user's pick. "Who may do what." *May* is permission, which
   is exactly the governance question; *can* is mere ability. Crate, npm,
   PyPI, GitHub orgs, whomay.dev/.io/.org all free, no product collision.
   Proposed: crates `whomay-*`, org `whomay-project`, site whomay.dev.
   Positioning line against WhoCan if ever needed: "WhoCan tells you who
   can. Whomay tells you who may."
2. **Whoholds**: "who holds what"; fully free, no collision.
3. **Privyto**: "who is privy to what"; free except .com/.io; Privy
   (privy.io) adjacency to weigh.
4. **Clearance**: the enterprise word; domains taken, generic.

Backups: Grantee (legal and exact, domains taken), Shearline (evocative,
fully free), Whosekey (fully free, awkward to say).

Also checked and dropped this round: Ableto (AbleTo Inc., US health
company), Letin and Whosin (domains and org taken), Holder and Bearer
(crates taken).

## Slogans (Whomay)

Said quickly, "Whomay" sounds like "human". The product earns that echo:
every account must map to a person or to a person who owns it, every grant
carries who requested and who approved it, and certification is a human
decision recorded as evidence. Lean on it.

Short, for the logo line:

- **Whomay. Who may, and why.**
- **Access answers to a human.**
- **Every permission has a human behind it.**
- **Permission is a human decision.**
- **Know who may.**

With the pun made explicit:

- **Whomay. Human-shaped access governance.**
- **Who may? Whomay.**
- **Humans ask who may. Whomay answers.**

Product principles the slogan can point at:

- No orphan access: every account resolves to a human, or to a human owner.
- No anonymous grants: every entitlement records who asked and who said yes.
- Reviews are decisions by people, kept as evidence, not alerts from a bot.

Style note: keep it one word, lowercase in code and logo (`whomay`), capital
W in prose. "WhoMay" with a capital M breaks the "human" sound and reads
like WhoCan.
