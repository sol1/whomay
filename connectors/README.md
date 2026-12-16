# Native connectors

One crate per connector, implementing `whomay_connector::Connector`. Native
connectors are for systems Baton does not cover and for primary IdPs where
whomay wants webhook or delta-driven updates rather than full-sync polling.
First candidates, in order: Entra ID over Microsoft Graph, Authentik over its
REST API, then Active Directory over `ldap3` for the agent. Nothing here yet.
