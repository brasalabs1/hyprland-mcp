# Arch package inventory
- list_packages with optional search query -> installed names/versions.
- package_info with exact returned name -> installed metadata. Distinguish not installed from backend unavailable.
- This backend is read-only. It does not query remote repositories, refresh the package database, install, remove or upgrade. When user wants a system transaction, prepare a separate plan and seek applicable authorization; do not execute via GUI terminal workaround.
