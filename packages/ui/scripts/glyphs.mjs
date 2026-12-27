// Builds src/glyphs.json: monochrome brand marks from simple-icons for common
// sites, keyed by domain. Run after changing the list or upgrading simple-icons:
//   bun packages/ui/scripts/glyphs.mjs
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import * as icons from "simple-icons";

// domain slug, then any extra domains that use the same mark
const SITES = `
google.com google accounts.google.com google.co.uk google.de google.fr
gmail.com gmail mail.google.com
youtube.com youtube youtu.be
drive.google.com googledrive
docs.google.com googledocs
maps.google.com googlemaps
meet.google.com googlemeet
calendar.google.com googlecalendar
photos.google.com googlephotos
play.google.com googleplay
cloud.google.com googlecloud console.cloud.google.com
analytics.google.com googleanalytics
ads.google.com googleads
firebase.google.com firebase
github.com github githubusercontent.com
gitlab.com gitlab
bitbucket.org bitbucket
codeberg.org codeberg
sourceforge.net sourceforge
facebook.com facebook fb.com
messenger.com messenger
instagram.com instagram
threads.net threads threads.com
x.com x twitter.com
reddit.com reddit
pinterest.com pinterest
tumblr.com tumblr
snapchat.com snapchat
tiktok.com tiktok
quora.com quora
mastodon.social mastodon
bsky.app bluesky
vk.com vk
whatsapp.com whatsapp web.whatsapp.com
telegram.org telegram web.telegram.org
signal.org signal
discord.com discord discord.gg discordapp.com
twitch.tv twitch
wechat.com wechat
line.me line
viber.com viber
kakaocorp.com kakaotalk
weibo.com sinaweibo
bilibili.com bilibili
netflix.com netflix
crunchyroll.com crunchyroll
plex.tv plex
vimeo.com vimeo
dailymotion.com dailymotion
spotify.com spotify open.spotify.com
soundcloud.com soundcloud
bandcamp.com bandcamp
deezer.com deezer
tidal.com tidal
last.fm lastdotfm
audible.com audible
music.apple.com applemusic
tv.apple.com appletv
apple.com apple appleid.apple.com
icloud.com icloud
goodreads.com goodreads
imdb.com imdb
letterboxd.com letterboxd
steampowered.com steam steamcommunity.com store.steampowered.com
epicgames.com epicgames
playstation.com playstation
ea.com ea
ubisoft.com ubisoft
battle.net battledotnet blizzard.com
riotgames.com riotgames
leagueoflegends.com leagueoflegends
gog.com gogdotcom
humblebundle.com humblebundle
itch.io itchdotio
roblox.com roblox
paypal.com paypal
stripe.com stripe dashboard.stripe.com
venmo.com venmo
cash.app cashapp
revolut.com revolut
wise.com wise
n26.com n26
monzo.com monzo
klarna.com klarna
nubank.com.br nubank
coinbase.com coinbase
binance.com binance
robinhood.com robinhood
opensea.io opensea
americanexpress.com americanexpress
visa.com visa
mastercard.com mastercard
chase.com chase
bankofamerica.com bankofamerica
wellsfargo.com wellsfargo
hsbc.com hsbc
barclays.co.uk barclays
alipay.com alipay
ebay.com ebay ebay.co.uk ebay.de
etsy.com etsy
aliexpress.com aliexpress
shopify.com shopify
target.com target
ikea.com ikea
zalando.com zalando
nike.com nike
adidas.com adidas
hm.com handm
uniqlo.com uniqlo
rakuten.com rakuten
mercadolivre.com.br mercadopago mercadolibre.com
airbnb.com airbnb
booking.com bookingdotcom
expedia.com expedia
tripadvisor.com tripadvisor
ryanair.com ryanair
easyjet.com easyjet
lufthansa.com lufthansa
uber.com uber
ubereats.com ubereats
lyft.com lyft
grab.com grab
doordash.com doordash
deliveroo.co.uk deliveroo
instacart.com instacart
ifood.com.br ifood
starbucks.com starbucks
mcdonalds.com mcdonalds
yelp.com yelp
foursquare.com foursquare
zillow.com zillow
nextdoor.com nextdoor
meetup.com meetup
ticketmaster.com ticketmaster
dropbox.com dropbox
box.com box
mega.nz mega mega.io
nextcloud.com nextcloud
synology.com synology
backblaze.com backblaze
proton.me proton account.proton.me
protonmail.com protonmail
protonvpn.com protonvpn
tuta.com tuta
zoho.com zoho
duckduckgo.com duckduckgo
mozilla.org mozilla accounts.firefox.com
firefox.com firefoxbrowser
brave.com brave
opera.com opera
vivaldi.com vivaldi
torproject.org torproject
notion.so notion notion.com
zoom.us zoom zoom.com
trello.com trello
atlassian.com atlassian atlassian.net
jira.com jira
confluence.com confluence
asana.com asana
clickup.com clickup
linear.app linear
miro.com miro
airtable.com airtable
evernote.com evernote
todoist.com todoist
obsidian.md obsidian
calendly.com calendly
hubspot.com hubspot
mailchimp.com mailchimp
zendesk.com zendesk
intercom.com intercom
figma.com figma
behance.net behance
dribbble.com dribbble
deviantart.com deviantart
artstation.com artstation
unsplash.com unsplash
flickr.com flickr
medium.com medium
substack.com substack
wordpress.com wordpress wordpress.org
squarespace.com squarespace
wix.com wix
godaddy.com godaddy
namecheap.com namecheap
porkbun.com porkbun
hostinger.com hostinger
ovhcloud.com ovh ovh.com
hetzner.com hetzner
cloudflare.com cloudflare dash.cloudflare.com
digitalocean.com digitalocean
vercel.com vercel
netlify.com netlify
render.com render
fly.io flydotio
railway.app railway railway.com
supabase.com supabase
mongodb.com mongodb
npmjs.com npm
pypi.org pypi
crates.io rust rust-lang.org
docker.com docker hub.docker.com
stackoverflow.com stackoverflow
stackexchange.com stackexchange
anthropic.com anthropic
claude.ai claude
huggingface.co huggingface
kaggle.com kaggle
codesandbox.io codesandbox
replit.com replit
glitch.com glitch
jetbrains.com jetbrains
postman.com postman
sentry.io sentry
datadoghq.com datadog
grafana.com grafana
okta.com okta
auth0.com auth0
circleci.com circleci
jenkins.io jenkins
terraform.io terraform
hashicorp.com hashicorp
tailscale.com tailscale
bitwarden.com bitwarden
lastpass.com lastpass
1password.com 1password
keybase.io keybase
nordvpn.com nordvpn
expressvpn.com expressvpn
mullvad.net mullvad
surfshark.com surfshark
hackthebox.com hackthebox
tryhackme.com tryhackme
leetcode.com leetcode
hackerrank.com hackerrank
codewars.com codewars
dev.to devdotto
hashnode.com hashnode
producthunt.com producthunt
ycombinator.com ycombinator news.ycombinator.com
unity.com unity
unrealengine.com unrealengine
blender.org blender
ubuntu.com ubuntu
archlinux.org archlinux
debian.org debian
python.org python
go.dev go
nodejs.org nodedotjs
deno.com deno
bun.sh bun
expo.dev expo
duolingo.com duolingo
coursera.org coursera
udemy.com udemy
khanacademy.org khanacademy
wikipedia.org wikipedia
archive.org internetarchive
patreon.com patreon
kickstarter.com kickstarter
gofundme.com gofundme
fiverr.com fiverr
upwork.com upwork
glassdoor.com glassdoor
indeed.com indeed
strava.com strava
fitbit.com fitbit
garmin.com garmin
peloton.com peloton
nytimes.com newyorktimes
theguardian.com theguardian
cnn.com cnn
tinder.com tinder
samsung.com samsung
sony.com sony
dell.com dell
hp.com hp
lenovo.com lenovo
asus.com asus
razer.com razer
nvidia.com nvidia
amd.com amd
intel.com intel
raspberrypi.com raspberrypi
arduino.cc arduino
tesla.com tesla
ups.com ups
fedex.com fedex
dhl.com dhl
usps.com usps
verizon.com verizon
att.com atandt
vodafone.com vodafone
orange.com orange
max.com max hbomax.com
paramountplus.com paramountplus
gmx.net gmx gmx.com
pay.google.com googlepay
drive.proton.me protondrive
mailbox.org mailbox
sky.com sky
vinted.com vinted
allegro.pl allegro
trivago.com trivago
sncf-connect.com sncf
bahn.de deutschebahn
klm.com klm
airfrance.com airfrance
iberia.com iberia
emirates.com emirates
qatarairways.com qatarairways
turkishairlines.com turkishairlines
delta.com delta
united.com unitedairlines
aa.com americanairlines
southwest.com southwestairlines
jetblue.com jetblue
zomato.com zomato
swiggy.com swiggy
paytm.com paytm
phonepe.com phonepe
shopee.com shopee
gojek.com gojek
picpay.com picpay
baidu.com baidu
naver.com naver
`;

const bySlug = new Map(Object.values(icons).filter((i) => i && typeof i === "object" && "slug" in i).map((i) => [i.slug, i]));
const out = { icons: {}, titles: {}, domains: {} };
const missing = [];

for (const line of SITES.trim().split("\n")) {
  const [domain, slug, ...more] = line.trim().split(/\s+/);
  const icon = bySlug.get(slug);
  if (!icon) {
    missing.push(`${domain} (${slug})`);
    continue;
  }
  out.icons[slug] = icon.path;
  out.titles[slug] = icon.title;
  for (const d of [domain, ...more]) out.domains[d] = slug;
}

const file = fileURLToPath(new URL("../src/glyphs.json", import.meta.url));
writeFileSync(file, JSON.stringify(out) + "\n");
const bytes = JSON.stringify(out).length;
console.log(`${Object.keys(out.icons).length} marks, ${Object.keys(out.domains).length} domains, ${(bytes / 1024).toFixed(0)} KiB`);
if (missing.length) console.log(`not in simple-icons, first letter instead: ${missing.join(", ")}`);
