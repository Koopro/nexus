# Bring Homepage links to the Nexus dashboard

On **Dashboard → Customize → Import Homepage labels**, select one connected Docker machine
and choose **Read labels**. Check the names and displayed destinations, select the apps you want,
then choose **Add to draft**. The regular dashboard editor lets you rearrange the tiles or cancel;
**Done** is what saves the shared dashboard. Manual app and widget creation is unchanged.

This path reads three existing [Homepage discovery labels](https://gethomepage.dev/configs/docker/)
from container list metadata: `homepage.name`, `homepage.href`, and optional `homepage.group`.
The group helps you recognize the entry in the preview; it is not carried into the dashboard.
The supported destinations are plain absolute HTTP(S) addresses, including an optional path.
Credentials, query strings, fragments, ambiguous URL syntax and unresolved templates are not
accepted. Only import links intended for the whole dashboard audience. Don't place secrets in
label text or embed bearer credentials in a URL path.

The preview requires the existing Operator role and an accessible machine with Docker enabled.
It is one manual, time-bounded metadata request, not a scan of environment variables, full
container configuration, or other labels. Widget configuration, API credentials, and icon URLs
are not imported. The scan inspects at most 128 returned container summaries, returns at most
48 unique links, and allows 24 selected tiles per draft import. A limited preview is indicated.

Nexus does not visit the imported links, download their favicons, or enable status checks for
those tiles. They use local letter icons, and the links are opened only if someone chooses to
open a tile. Existing tiles with the same normalized destination are skipped during review.
