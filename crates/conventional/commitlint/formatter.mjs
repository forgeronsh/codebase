// The formatter Codebase gives commitlint (`--format`): the whole report as one JSON document,
// the machine output that commitlint's own formatters do not offer.
export default function format(report) {
  return JSON.stringify(report);
}
