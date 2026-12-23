-- ADR-0020: when a person starts, as the people source says (Entra's
-- employeeHireDate, a JumpCloud custom attribute) or as an operator said
-- on a joiner case. A date in the future marks someone not yet started.
alter table identity add column starts_at date;
