// inkrun: a little behaviour on top of a server-rendered paper.
// No framework, no tracker, no third-party script.
(function () {
  "use strict";

  var live = function (text) {
    var region = document.getElementById("live-status");
    if (!region) {
      region = document.createElement("p");
      region.id = "live-status";
      region.className = "visually-hidden";
      region.setAttribute("role", "status");
      document.body.appendChild(region);
    }
    region.textContent = text;
  };

  // Ask before doing something irreversible (on the form or on one button).
  var confirmSubmit = function (target) {
    var message = target.getAttribute("data-confirm") || "Are you sure?";
    return window.confirm(message);
  };
  document.querySelectorAll("form[data-confirm]").forEach(function (form) {
    form.addEventListener("submit", function (event) {
      if (!confirmSubmit(form)) event.preventDefault();
    });
  });
  document.querySelectorAll("button[data-confirm], input[data-confirm]").forEach(function (button) {
    button.addEventListener("click", function (event) {
      if (!confirmSubmit(button)) event.preventDefault();
    });
  });

  // Guard against a double submit; the button keeps its name and value.
  document.querySelectorAll("form").forEach(function (form) {
    var sending = false;
    form.addEventListener("submit", function (event) {
      if (sending) {
        event.preventDefault();
        return;
      }
      sending = true;
      var button = form.querySelector('button[type="submit"], button:not([type])');
      if (button) button.setAttribute("aria-busy", "true");
      window.setTimeout(function () { sending = false; }, 8000);
    });
  });

  // Copy a media path, and say so out loud.
  document.querySelectorAll("[data-copy]").forEach(function (button) {
    button.addEventListener("click", function () {
      var text = button.getAttribute("data-copy") || "";
      var done = function () {
        var old = button.textContent;
        button.textContent = "Copied";
        live("Path copied: " + text);
        window.setTimeout(function () { button.textContent = old; }, 1500);
      };
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(done, function () {
          live("The path could not be copied");
        });
      }
    });
  });

  // The editor: a slug from the headline, and a preview from the server.
  var editor = document.querySelector("[data-editor]");
  if (!editor) return;

  var title = editor.querySelector("[data-title]");
  var slug = editor.querySelector("[data-slug]");
  var body = editor.querySelector("[data-body]");
  var preview = editor.querySelector("[data-preview]");
  var csrfField = editor.querySelector('input[name="_csrf"]');
  var slugTouched = slug && slug.value.length > 0;

  if (slug) {
    slug.addEventListener("input", function () { slugTouched = true; });
  }
  if (title && slug) {
    title.addEventListener("input", function () {
      if (slugTouched) return;
      var s = title.value.toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "")
        .slice(0, 80);
      slug.value = s;
    });
  }

  if (!body || !preview || !csrfField) return;
  var timer = null;
  var controller = null;
  var lastBody = null;

  function refresh() {
    var value = body.value;
    if (value === lastBody) return;
    lastBody = value;
    if (controller) controller.abort();
    controller = new AbortController();
    preview.setAttribute("aria-busy", "true");
    var data = new URLSearchParams();
    data.set("_csrf", csrfField.value);
    data.set("body", value);
    data.set("title", title ? title.value : "");
    fetch("/admin/preview", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", "X-Requested-With": "fetch" },
      body: data.toString(),
      signal: controller.signal,
      credentials: "same-origin"
    }).then(function (response) {
      if (!response.ok) throw new Error("preview failed");
      return response.text();
    }).then(function (html) {
      preview.innerHTML = html;
      preview.setAttribute("aria-busy", "false");
    }).catch(function () {
      preview.setAttribute("aria-busy", "false");
    });
  }

  body.addEventListener("input", function () {
    if (timer) window.clearTimeout(timer);
    timer = window.setTimeout(refresh, 450);
  });
  if (body.value.trim().length > 0) {
    timer = window.setTimeout(refresh, 200);
  }
})();
