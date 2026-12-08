#!/bin/sh
# A smoke test for a running inkrun. It checks that every public route answers
# with the status it should, and, when INKRUN_ADMIN_PASSWORD is set, that the
# desk opens and its pages answer too.
#
#   INKRUN_URL=http://127.0.0.1:8080 sh scripts/smoke.sh
set -eu

BASE="${INKRUN_URL:-http://127.0.0.1:8080}"
JAR="$(mktemp)"
trap 'rm -f "$JAR"' EXIT
pass=0
fail=0

check() {
  expected="$1"
  path="$2"
  shift 2
  code="$(curl -s -o /dev/null -w '%{http_code}' "$@" "$BASE$path" || true)"
  if [ "$code" = "$expected" ]; then
    pass=$((pass + 1))
    printf 'ok   %-3s %s\n' "$code" "$path"
  else
    fail=$((fail + 1))
    printf 'FAIL %-3s (wanted %s) %s\n' "$code" "$expected" "$path"
  fi
}

check 200 /
check 200 /archive
check 200 /tags
check 200 /search
check 200 "/search?q=inkrun"
check 200 /about
check 200 /rss.xml
check 200 /robots.txt
check 200 /static/style.css
check 200 /static/app.js
check 200 /static/fonts/zilla-slab-700.woff2
check 200 /admin/login
check 200 /login
check 200 /register
check 404 /post/does-not-exist
check 404 /media/does-not-exist.png
check 404 /admin/nope
check 405 / -X PUT
check 303 /admin

if [ -n "${INKRUN_ADMIN_PASSWORD:-}" ]; then
  curl -s -c "$JAR" -o /dev/null -X POST -d "password=$INKRUN_ADMIN_PASSWORD" "$BASE/admin/login"
  check 200 /admin -b "$JAR"
  check 200 /admin/posts -b "$JAR"
  check 200 /admin/posts/new -b "$JAR"
  check 200 /admin/media -b "$JAR"
  check 200 /admin/comments -b "$JAR"
  check 404 /admin/posts/not-a-number/edit -b "$JAR"
  check 403 /admin/posts/save -b "$JAR" -X POST -d "title=x"
else
  printf 'skip the desk checks (set INKRUN_ADMIN_PASSWORD)\n'
fi

printf '%s passed, %s failed\n' "$pass" "$fail"
[ "$fail" = 0 ]
