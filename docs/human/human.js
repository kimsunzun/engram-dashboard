// Language switch of the picture pages in docs/human/: English by default, ?lang=ko or the button for Korean, choice kept.
// Load it in <head> without defer, so the page never paints in the other language first.
(function () {
  var KEY = 'engram-docs-lang'
  var root = document.documentElement
  function valid(v) { return v === 'en' || v === 'ko' ? v : null }
  function stored() { try { return localStorage.getItem(KEY) } catch (e) { return null } }
  var asked = null
  try { asked = valid(new URLSearchParams(location.search).get('lang')) } catch (e) {}
  function apply(lang) {
    root.setAttribute('data-lang', lang)
    root.lang = lang
    document.title = root.getAttribute('data-title-' + lang) || document.title
    document.querySelectorAll('.langsw button').forEach(function (b) {
      b.setAttribute('aria-pressed', String(b.getAttribute('data-set-lang') === lang))
    })
    document.querySelectorAll('svg[data-aria-ko]').forEach(function (s) {
      if (!s.hasAttribute('data-aria-en')) s.setAttribute('data-aria-en', s.getAttribute('aria-label'))
      s.setAttribute('aria-label', s.getAttribute('data-aria-' + lang))
    })
  }
  var lang = asked || valid(stored()) || 'en'
  root.setAttribute('data-js', '')
  apply(lang)
  document.addEventListener('DOMContentLoaded', function () {
    document.querySelectorAll('.langsw button').forEach(function (b) {
      b.addEventListener('click', function () {
        var next = b.getAttribute('data-set-lang')
        try { localStorage.setItem(KEY, next) } catch (e) {}
        apply(next)
      })
    })
    apply(lang)
  })
})()
