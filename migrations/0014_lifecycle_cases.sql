-- ADR-0020: the leaver case becomes one kind of lifecycle case. Joiner,
-- mover and suspender cases will share these tables; every id is kept so
-- the links in people's mail still resolve.

alter type leaver_status rename to lifecycle_status;
alter table leaver_case rename to lifecycle_case;
alter table leaver_item rename to lifecycle_item;

alter table lifecycle_case
    add column kind                 text not null default 'leaver'
                                    check (kind in ('joiner', 'mover', 'leaver', 'suspender')),
    -- who opened it; null: whomay, from an observation
    add column opened_by            uuid references app_user (id),
    -- the last day, the start date, or the first day away
    add column effective_at         date,
    -- a suspension's planned return
    add column until                date,
    -- for a joiner or mover: the person whose access is the template
    add column template_identity_id uuid references identity (id),
    add column note                 text;
drop index leaver_case_open_idx;
create unique index lifecycle_case_open_idx on lifecycle_case (identity_id, kind) where status = 'open';
alter index leaver_case_org_idx rename to lifecycle_case_org_idx;

-- An item's kind is now what is to happen (remove, add, disable, check)
-- and its target is the evidence: an account or a grant, cleared when a
-- sync shows it gone; an app with no backing, which only a person can
-- confirm; or an entitlement to be added.
alter table lifecycle_item rename column kind to target;
alter table lifecycle_item drop constraint leaver_item_kind_check;
alter table lifecycle_item drop constraint leaver_item_grant_kind;
alter table lifecycle_item alter column account_id drop not null;
alter table lifecycle_item
    add column kind           text not null default 'remove'
                              check (kind in ('remove', 'add', 'disable', 'check')),
    add column app_id         uuid references application (id) on delete cascade,
    add column entitlement_id uuid references entitlement (id),
    add constraint lifecycle_item_target check (target in ('account', 'grant', 'app', 'entitlement')),
    add constraint lifecycle_item_target_columns check (
        case target
            when 'grant'       then grant_id is not null and account_id is not null
            when 'account'     then account_id is not null
            when 'app'         then app_id is not null
            when 'entitlement' then entitlement_id is not null
        end);
alter index leaver_item_account_idx rename to lifecycle_item_account_idx;
alter index leaver_item_grant_idx rename to lifecycle_item_grant_idx;
alter index leaver_item_assignee_idx rename to lifecycle_item_assignee_idx;
create unique index lifecycle_item_app_idx on lifecycle_item (case_id, app_id) where target = 'app';
