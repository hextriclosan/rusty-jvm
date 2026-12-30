package samples.javacore.process;

import java.io.BufferedWriter;
import java.io.File;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.time.Instant;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;

/**
 * Starts other programs: what they get, what they give back, how they end, and what the system
 * tells of them. The programs are those that each Unix has.
 */
public class ProcessExample {
    public static void main(String[] args) throws Exception {
        output();
        input();
        errors();
        exitCodes();
        surroundings();
        files();
        failures();
        signals();
        waiting();
        pipeline();
        handles();
    }

    private static Process shell(String command) throws IOException {
        return new ProcessBuilder("sh", "-c", command).start();
    }

    private static String textOf(Process process) throws IOException {
        return new String(process.getInputStream().readAllBytes());
    }

    private static void output() throws Exception {
        System.out.println("-- output");
        Process process = Runtime.getRuntime().exec(new String[] {"echo", "one", "two  three", ""});
        System.out.print(textOf(process));
        System.out.println("exit " + process.waitFor());

        // more than a pipe holds
        Process long_ = shell("i=0; while [ $i -lt 20000 ]; do echo line $i; i=$((i+1)); done");
        System.out.println(textOf(long_).lines().count() + " lines, exit " + long_.waitFor());
    }

    private static void input() throws Exception {
        System.out.println("-- input");
        Process process = new ProcessBuilder("tr", "a-z", "A-Z").start();
        try (BufferedWriter writer = process.outputWriter()) {
            writer.write("hello\nworld\n");
        }
        System.out.print(textOf(process));
        System.out.println("exit " + process.waitFor());
    }

    private static void errors() throws Exception {
        System.out.println("-- errors");
        Process apart = shell("echo good; echo bad >&2");
        System.out.print("output: " + textOf(apart));
        System.out.print("errors: " + new String(apart.getErrorStream().readAllBytes()));
        Process together = new ProcessBuilder("sh", "-c", "echo good; echo bad >&2")
                .redirectErrorStream(true).start();
        System.out.println("together: " + textOf(together).lines().toList()
                + ", " + together.getErrorStream().read());
    }

    private static void exitCodes() throws Exception {
        System.out.println("-- exit codes");
        for (int code : new int[] {0, 1, 42, 255}) {
            Process process = shell("exit " + code);
            System.out.print(process.waitFor() + (process.isAlive() ? " alive " : " "));
        }
        System.out.println();
    }

    private static void surroundings() throws Exception {
        System.out.println("-- environment and directory");
        ProcessBuilder builder = new ProcessBuilder("sh", "-c", "echo \"$NAME-$HOME-$EMPTY\"; pwd");
        Map<String, String> environment = builder.environment();
        environment.put("NAME", "a value=with an equals sign");
        environment.put("EMPTY", "");
        environment.remove("HOME");
        builder.directory(new File("/"));
        System.out.print(textOf(builder.start()));
    }

    private static void files() throws Exception {
        System.out.println("-- files");
        Path directory = Files.createTempDirectory("processes");
        File in = directory.resolve("in").toFile();
        File out = directory.resolve("out").toFile();
        Files.writeString(in.toPath(), "b\na\nc\n");
        ProcessBuilder sort = new ProcessBuilder("sort").redirectInput(in).redirectOutput(out);
        Process process = sort.start();
        System.out.println("exit " + process.waitFor() + ", nothing to read: " + process.getInputStream().read());
        System.out.println(Files.readAllLines(out.toPath()));
        sort.redirectOutput(ProcessBuilder.Redirect.appendTo(out)).start().waitFor();
        System.out.println(Files.readAllLines(out.toPath()));
        new ProcessBuilder("echo", "to the output of this program").inheritIO().start().waitFor();

        // a text that names no program to run it is one for the shell
        File script = directory.resolve("script").toFile();
        Files.writeString(script.toPath(), "echo script: $1\n");
        script.setExecutable(true);
        System.out.print(textOf(new ProcessBuilder(script.getPath(), "argument").start()));
    }

    private static void failures() {
        System.out.println("-- programs that do not start");
        for (String program : List.of("no-such-program", "./no-such-program", "/etc", "/etc/hosts", "")) {
            try {
                new ProcessBuilder(program, "argument").start();
            } catch (IOException e) {
                System.out.println(e.getMessage() + "| " + e.getCause());
            }
        }
        try {
            new ProcessBuilder("ls").directory(new File("/no/such/directory")).start();
        } catch (IOException e) {
            System.out.println(e.getMessage() + "| " + e.getCause());
        }
    }

    private static void signals() throws Exception {
        System.out.println("-- processes that are ended");
        Process asked = new ProcessBuilder("sleep", "600").start();
        System.out.println("alive: " + asked.isAlive());
        try {
            asked.exitValue();
        } catch (IllegalThreadStateException e) {
            System.out.println(e.getMessage());
        }
        asked.destroy();
        System.out.println("exit " + asked.waitFor() + ", alive: " + asked.isAlive());
        Process forced = new ProcessBuilder("sleep", "600").start();
        System.out.println("exit " + forced.destroyForcibly().waitFor());
        // nobody reads what it writes, which ends a program that does not care
        Process writer = new ProcessBuilder("yes").start();
        writer.getInputStream().close();
        System.out.println("exit " + writer.waitFor());
    }

    private static void waiting() throws Exception {
        System.out.println("-- waiting");
        Process process = new ProcessBuilder("sleep", "600").start();
        System.out.println("in time: " + process.waitFor(30, TimeUnit.MILLISECONDS));
        var exit = process.onExit().thenApply(ended -> "exit " + ended.exitValue());
        process.destroy();
        System.out.println(exit.get());
    }

    private static void pipeline() throws Exception {
        System.out.println("-- a pipeline");
        List<Process> processes = ProcessBuilder.startPipeline(List.of(
                new ProcessBuilder("printf", "b\\na\\nb\\n"),
                new ProcessBuilder("sort"),
                new ProcessBuilder("uniq")));
        System.out.println(textOf(processes.getLast()).lines().toList());
        for (Process process : processes) {
            System.out.print(process.waitFor() + " ");
        }
        System.out.println();
    }

    private static void handles() throws Exception {
        System.out.println("-- what the system tells");
        ProcessHandle self = ProcessHandle.current();
        Instant before = Instant.now();
        Process process = new ProcessBuilder("sleep", "600").start();
        ProcessHandle handle = process.toHandle();
        System.out.println("found: " + ProcessHandle.of(process.pid()).equals(java.util.Optional.of(handle)));
        System.out.println("parent: " + handle.parent().equals(java.util.Optional.of(self)));
        System.out.println("child: " + self.children().toList().contains(handle));
        System.out.println("descendant: " + self.descendants().toList().contains(handle));
        System.out.println("among all: " + ProcessHandle.allProcesses().toList().contains(handle));

        ProcessHandle.Info info = process.info();
        System.out.println("command: " + info.command().orElseThrow().endsWith("sleep"));
        System.out.println("arguments: " + List.of(info.arguments().orElseThrow()));
        System.out.println("command line: " + info.commandLine().orElseThrow().endsWith("sleep 600"));
        System.out.println("user: " + info.user().equals(self.info().user()));
        // the system tells it by a tick of its clock
        Duration late = Duration.between(before, info.startInstant().orElseThrow()).abs();
        System.out.println("started: " + (late.compareTo(Duration.ofSeconds(5)) < 0));
        System.out.println("time of this process: "
                + (self.info().totalCpuDuration().orElseThrow().toNanos() > 0));

        System.out.println("destroyed: " + handle.destroy());
        handle.onExit().get();
        System.out.println("alive: " + handle.isAlive() + ", " + ProcessHandle.of(process.pid()).isPresent());
        try {
            self.destroy();
        } catch (IllegalStateException e) {
            System.out.println(e.getMessage());
        }
    }
}
