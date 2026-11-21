import Darwin
import Foundation

let arguments = Array(CommandLine.arguments.dropFirst())
do {
    try CLI.run(arguments: arguments)
} catch {
    CLI.printFailure(error, arguments: arguments)
    exit(1)
}
