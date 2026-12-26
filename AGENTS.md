# Koala development

Keep connections, agents and tools separate. A connection owns credentials and access. An agent owns instructions, triggers, checkpoints and delivery policy. Tools perform one operation on explicit input. Use the same implementations in chats and agents.

Send every chat and agent request to the selected model. The model selects actions. Validate arguments and permissions before execution. Return empty results and failures to the run inspector. Never replace a failed model decision with an automatic connector action.

Preserve IDs, projects, scoped memory, agent schedules and history. Keep the editor available while connection checks run. Give each setting a clear label and keep actions separate. Test desktop and narrow layouts. Avoid unnecessary explanatory copy.

Use temporary profiles and synthetic data. Never commit private records, personal defaults, local keys, tool transcripts, exports or build output. Follow CONTRIBUTING.md. Preserve the legacy file format identifiers when changing branding. Use a stable Apple identity for local packaging.

Keep this repository private until the owner approves publication. Never publish a release or change visibility without explicit authorization.
