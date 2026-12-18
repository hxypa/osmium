# Sponsor card

Osmium shows a small card in its sidebar. It reads `ads.json` from this folder every few hours, so you can change it without releasing a new version.

```json
{
  "ads": [
    {
      "label": "sponsored",
      "title": "Your product name",
      "text": "One short sentence, up to 160 characters.",
      "url": "https://example.com/?ref=osmium",
      "button": "learn more"
    }
  ]
}
```

- **label**: the small tag on the card, such as `sponsored` or `affiliate`. Keep it honest.
- **url**: must start with `https://`. Leave it empty for a card without a button.
- Several entries rotate every 40 seconds, and the card shows a "next" button.
- With an empty list, the card asks people to star the project on GitHub.
