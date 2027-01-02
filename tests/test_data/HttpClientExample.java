package samples.javacore.net.httpclient;

import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.net.ConnectException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpRequest.BodyPublishers;
import java.net.http.HttpResponse;
import java.net.http.HttpResponse.BodyHandlers;
import java.net.http.HttpTimeoutException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** {@code java.net.http.HttpClient} with a server of the same program. */
public class HttpClientExample {
    public static void main(String[] args) throws Exception {
        // the server closes a connection that brings no request for 30 seconds, which a VM that
        // collects the garbage at every step takes to send one
        System.setProperty("sun.net.httpserver.idleInterval", "36000");
        CountDownLatch end = new CountDownLatch(1);
        HttpServer server = HttpServer.create(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0);
        String address = "http://127.0.0.1:" + server.getAddress().getPort();
        try (ExecutorService threads = Executors.newCachedThreadPool()) {
            server.setExecutor(threads);
            server.createContext("/echo", HttpClientExample::echo);
            server.createContext("/lines", HttpClientExample::lines);
            server.createContext("/moved", exchange -> {
                exchange.getResponseHeaders().add("Location", "/lines");
                exchange.sendResponseHeaders(302, -1);
                exchange.close();
            });
            server.createContext("/never", exchange -> {
                try {
                    end.await();
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                }
                exchange.close();
            });
            server.start();
            try (HttpClient client = HttpClient.newBuilder().followRedirects(HttpClient.Redirect.NORMAL).build()) {
                requests(client, address);
                manyAtOnce(client, address);
                failures(client, address);
                end.countDown();
                server.stop(0);
                try {
                    client.send(HttpRequest.newBuilder(URI.create(address)).build(), BodyHandlers.discarding());
                } catch (ConnectException e) {
                    System.out.println("no server: " + e.getClass());
                }
            } finally {
                end.countDown();
                server.stop(0);
            }
        }
    }

    private static void requests(HttpClient client, String address) throws Exception {
        HttpRequest post = HttpRequest.newBuilder(URI.create(address + "/echo"))
                .header("X-Own", "a value").POST(BodyPublishers.ofString("some text")).build();
        HttpResponse<String> response = client.send(post, BodyHandlers.ofString());
        System.out.println(response.statusCode() + " " + response.body() + ", " + response.version() + ", "
                + response.headers().firstValue("X-Method").orElse("none") + ", "
                + response.headers().firstValue("X-Own").orElse("none"));

        HttpResponse<java.util.stream.Stream<String>> lines =
                client.send(HttpRequest.newBuilder(URI.create(address + "/moved")).build(), BodyHandlers.ofLines());
        System.out.println(lines.uri().getPath() + ", lines: " + lines.body().count() + ", from "
                + lines.previousResponse().map(HttpResponse::statusCode).orElse(0));

        Path file = Files.createTempFile("http-client", ".txt");
        try {
            HttpRequest get = HttpRequest.newBuilder(URI.create(address + "/lines")).build();
            System.out.println("file: " + Files.size(client.send(get, BodyHandlers.ofFile(file)).body()));
            HttpRequest put = HttpRequest.newBuilder(URI.create(address + "/echo")).PUT(BodyPublishers.ofFile(file)).build();
            System.out.println("back: " + client.send(put, BodyHandlers.ofByteArray()).body().length);
        } finally {
            Files.delete(file);
        }
    }

    private static void manyAtOnce(HttpClient client, String address) {
        List<CompletableFuture<Integer>> lengths = new ArrayList<>();
        for (int i = 0; i < 10; i++) {
            HttpRequest put = HttpRequest.newBuilder(URI.create(address + "/echo"))
                    .PUT(BodyPublishers.ofByteArray(new byte[i * 1000])).build();
            lengths.add(client.sendAsync(put, BodyHandlers.ofByteArray()).thenApply(response -> response.body().length));
        }
        System.out.println("at once: " + lengths.stream().mapToInt(CompletableFuture::join).sum());
    }

    private static void failures(HttpClient client, String address) throws Exception {
        HttpRequest none = HttpRequest.newBuilder(URI.create(address + "/none")).build();
        System.out.println("none: " + client.send(none, BodyHandlers.discarding()).statusCode());
        HttpRequest never = HttpRequest.newBuilder(URI.create(address + "/never")).timeout(Duration.ofMillis(200)).build();
        try {
            client.send(never, BodyHandlers.discarding());
        } catch (HttpTimeoutException e) {
            // it is an HttpConnectTimeoutException if the time was over before the connection was made
            System.out.println("never: " + (e.getMessage().endsWith("timed out")));
        }
    }

    private static void echo(HttpExchange exchange) throws IOException {
        byte[] body = exchange.getRequestBody().readAllBytes();
        exchange.getResponseHeaders().add("X-Method", exchange.getRequestMethod());
        String own = exchange.getRequestHeaders().getFirst("X-Own");
        if (own != null) {
            exchange.getResponseHeaders().add("X-Own", own);
        }
        exchange.sendResponseHeaders(200, body.length == 0 ? -1 : body.length);
        exchange.getResponseBody().write(body);
        exchange.close();
    }

    private static void lines(HttpExchange exchange) throws IOException {
        exchange.sendResponseHeaders(200, 0);
        for (int i = 0; i < 300; i++) {
            exchange.getResponseBody().write(("line " + i + "\n").getBytes());
        }
        exchange.close();
    }
}
