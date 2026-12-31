# Arch package inventory
- list_packages {query?} -> installed names/versions. Use a narrow query rather than dumping inventory into small context.
- package_info {name} with exact package name -> installed flag/metadata. Distinguish not installed from backend error.
- Read-only backend: no remote repository query, refresh, install, removal or upgrade. If a system transaction is requested, prepare separate plan and obtain applicable authorization. Do not use GUI terminal as a workaround.
