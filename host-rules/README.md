# Shared host rules

Every Osmium install downloads `hosts.json` from this folder at startup (Settings → file hosts).
When a file host changes its page, add or edit a rule here and every user gets the fix without a new release.

A rule is a short recipe: which domains it covers, and the steps that lead from the pasted link to the real file:

```json
{
  "rules": [
    {
      "name": "examplehost",
      "domains": ["examplehost.com"],
      "id_regex": "examplehost\\.com/([A-Za-z0-9]+)",
      "steps": [
        { "url": "https://examplehost.com/{id}", "regex": "href=\"(https://cdn[^\"]+)\"" }
      ],
      "max_connections": 2,
      "referer": true
    }
  ]
}
```

Each step can `GET` or `POST` (`"method": "POST"`, `"form": {...}`), then pick the next link with a `regex` (first capture group), a `json` path such as `"data.url"`, or a response `header` such as `"hx-redirect"` or `"location"`.

Placeholders you can use in a step's `url` and `form` values:

| Placeholder | Meaning |
|---|---|
| `{link}` | the pasted link |
| `{id}` | the `id_regex` capture |
| `{prev}` | the previous step's result |

Rules are checked before the built-in resolvers, so they can override them too.
