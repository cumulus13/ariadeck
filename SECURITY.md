# Security

- Managed mode lets the administrator set file paths (`log`, `save-session`, `dir`). Hooks need `ARIA2_ALLOW_HOOKS=true`.
- Single trusted administrator. Anyone signed in can choose the download folder and notification targets.
- Notification secrets and the RPC secret are masked in the API but stored unencrypted in PostgreSQL.
- Login is throttled per username (5 failures, 5 minutes); an attacker who knows the name can trigger it.
- An open event stream stays open after sign-out in another tab until it reconnects.
- Use HTTPS for remote access and never expose aria2's RPC port publicly.

Report issues to cumulus13@gmail.com.

## 👤 Author
        
[Hadi Cahyadi](mailto:cumulus13@gmail.com)
    

[![Buy Me a Coffee](https://www.buymeacoffee.com/assets/img/custom_images/orange_img.png)](https://www.buymeacoffee.com/cumulus13)

[![Donate via Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/cumulus13)
 
[Support me on Patreon](https://www.patreon.com/cumulus13)
