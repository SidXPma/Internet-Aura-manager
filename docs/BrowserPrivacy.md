# Browser extension privacy notice

Internet Aura Manager is developed by Sidhant. The extension and Windows app keep their settings on the device. They do not send browsing activity or usage statistics to Aura's developer.

- The video button checks for media elements on web pages where the browser grants site access. On request, the media, image and link pickers inspect URLs exposed by the current tab.
- When you ask Aura to download, the extension sends the selected URLs and download options to the Windows app through the browser's native messaging bridge. Aura saves queue entries locally. URLs can contain temporary access parameters. Clear an entry from your queue to remove its link from that history.
- Automatic handoff starts off. If you enable it, the extension reacts to eligible downloads and forwards the download URL after your browser starts the transfer. It skips private-window downloads. It does not take browser cookies, passwords or request headers.
- Extension preferences, including per-site choices, stay in local browser storage. The destination picker receives folder labels and IDs from the desktop app. The Windows app resolves the ID to a path locally.
- Once a job runs, the desktop app contacts the source and any supporting media URLs needed for the download. Your browser and its extension store apply their own policies.

Questions or reports can go to the [project issue tracker](https://github.com/SidXPma/Internet-Aura-manager/issues). Share a public example and leave private links out of reports.
