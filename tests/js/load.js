// A QML library the way Qt reads it: no `.pragma`, `.import "X.js" as Y` bound,
// everything at the top level reachable. `extra` brings what Qt would provide.
const fs = require("fs")
const path = require("path")
const vm = require("vm")

const PAGES = path.join(__dirname, "../../qml/pages")

function load(name, extra) {
    const context = vm.createContext(Object.assign({}, extra))
    const source = fs.readFileSync(path.join(PAGES, name), "utf8")
        .replace(/^\.pragma library.*$/m, "")
        .replace(/^\.import "([^"]+)" as (\w+).*$/gm, (line, file, alias) => {
            context[alias] = load(file, extra)
            return ""
        })
    vm.runInContext(source, context, { filename: name })
    return context
}

/// Values of another context carry its prototypes; compared as plain data.
function plain(value) {
    return JSON.parse(JSON.stringify(value))
}

module.exports = { load, plain }
