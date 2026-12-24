// The file access of the build-output scripts, passed in so that tests run them over a tree in memory. ADR-0543: a link or
//   junction is reported as 'link', never as the folder it points to.
import fs from 'node:fs'
import path from 'node:path'

/** Absence is an answer here (null, or an empty listing); every other error goes to the caller. */
function unlessAbsent(read, absent) {
  try {
    return read()
  } catch (err) {
    if (err.code === 'ENOENT') return absent
    throw err
  }
}

function kindOf(entry) {
  if (entry.isSymbolicLink()) return 'link'
  if (entry.isDirectory()) return 'dir'
  return entry.isFile() ? 'file' : 'other'
}

export const disk = {
  list: (dir) =>
    unlessAbsent(
      () => fs.readdirSync(dir, { withFileTypes: true }).map((e) => ({ name: e.name, kind: kindOf(e) })),
      [],
    ),
  mtime: (file) => unlessAbsent(() => fs.lstatSync(file).mtimeMs, null),
  /** Equal for two names of one file (hard links). */
  id: (file) =>
    unlessAbsent(() => {
      const stat = fs.lstatSync(file, { bigint: true })
      return `${stat.dev}:${stat.ino}`
    }, null),
  read: (file) => unlessAbsent(() => fs.readFileSync(file, 'utf8'), null),
  /** Under a temporary name first, so that a reader never sees half a file. */
  write(file, text) {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    const temporary = `${file}.${process.pid}.tmp`
    fs.writeFileSync(temporary, text)
    fs.renameSync(temporary, file)
  },
  append(file, text) {
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.appendFileSync(file, text)
  },
}

/** `parent/names…` when every step is a real folder in the listing of the one before it, else null. */
export function realFolder(files, parent, ...names) {
  let at = parent
  for (const name of names) {
    if (!files.list(at).some((e) => e.name === name && e.kind === 'dir')) return null
    at = path.join(at, name)
  }
  return at
}
