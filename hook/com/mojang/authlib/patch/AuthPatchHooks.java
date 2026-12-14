package com.mojang.authlib.patch;

import java.io.IOException;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.net.MalformedURLException;
import java.net.Proxy;
import java.net.URL;
import java.net.URLConnection;

/**
 * Injected into authlib by authlib-patcher. The placeholder strings below are
 * replaced in the constant pool with the routes passed to the CLI.
 * Compiled with --release 8 so it works with every authlib version.
 */
public final class AuthPatchHooks {
    private static final String JOIN = "@@AUTHPATCH_JOIN@@";
    private static final String HAS_JOINED = "@@AUTHPATCH_HAS_JOINED@@";
    private static final String PROFILE = "@@AUTHPATCH_PROFILE@@";
    /** Empty = leave Java's default User-Agent. */
    private static final String USER_AGENT = "@@AUTHPATCH_USER_AGENT@@";
    private static final String SESSION_PATH = "/session/minecraft/";
    /** Non-empty = print a line when the patched authlib is loaded. */
    private static final String LOG = "@@AUTHPATCH_LOG@@";

    static {
        // Loaded by the first redirected call, i.e. when the session service is created.
        if (LOG.length() != 0) {
            // String.valueOf keeps javac from folding the constants into one literal.
            System.out.println(new StringBuilder("[authlib-patcher] patched authlib loaded: join=")
                    .append(String.valueOf(JOIN))
                    .append(", hasJoined=").append(String.valueOf(HAS_JOINED))
                    .append(", profile=").append(String.valueOf(PROFILE))
                    .toString());
        }
    }

    private AuthPatchHooks() {
    }

    public static String rewrite(String url) {
        if (url == null) {
            return null;
        }
        int i = url.indexOf(SESSION_PATH);
        if (i < 0) {
            return url;
        }
        String rest = url.substring(i + SESSION_PATH.length());
        if (rest.equals("join")) {
            return JOIN;
        }
        if (rest.equals("hasJoined")) {
            return HAS_JOINED;
        }
        if (rest.startsWith("profile/")) {
            return profile(rest.substring("profile/".length()));
        }
        return url;
    }

    private static String profile(String uuid) {
        return PROFILE.contains("{uuid}") ? PROFILE.replace("{uuid}", uuid) : PROFILE + uuid;
    }

    /** Replacement for HttpAuthenticationService/HttpDiscoveryService.constantURL(String). */
    public static URL constantURL(String url) {
        String target = rewrite(url);
        try {
            return new URL(target);
        } catch (MalformedURLException e) {
            throw new Error("Couldn't create constant for " + target, e);
        }
    }

    /** Replacement for MinecraftServicesDiscoveryService.getUrl(Service, String) (authlib 10+). */
    public static String getUrl(Object discovery, Object service, String endpoint) {
        if ("join".equals(endpoint)) {
            return JOIN;
        }
        if ("verify".equals(endpoint) || "hasJoined".equals(endpoint)) {
            return HAS_JOINED;
        }
        if ("getProfileById".equals(endpoint)) {
            return profile("{profileId}");
        }
        try {
            for (Method m : discovery.getClass().getMethods()) {
                if (m.getName().equals("getUrl") && m.getParameterTypes().length == 2
                        && m.getReturnType() == String.class) {
                    return (String) m.invoke(discovery, service, endpoint);
                }
            }
        } catch (InvocationTargetException e) {
            throw AuthPatchHooks.<RuntimeException>sneakyThrow(e.getCause());
        } catch (IllegalAccessException e) {
            throw new IllegalStateException(e);
        }
        throw new IllegalStateException("getUrl not found on " + discovery.getClass());
    }

    /** Replacement for URL.openConnection(Proxy) in authlib: adds the User-Agent (e.g. for Cloudflare). */
    public static URLConnection openConnection(URL url, Proxy proxy) throws IOException {
        URLConnection connection = url.openConnection(proxy);
        if (USER_AGENT.length() != 0) {
            connection.setRequestProperty("User-Agent", USER_AGENT);
        }
        return connection;
    }

    /** Replacement for Property.hasSignature() at signature-check call sites. */
    public static boolean alwaysTrue(Object self) {
        return true;
    }

    /** Replacement for Property.isSignatureValid(PublicKey) / ServicesKeyInfo.validateProperty(Property). */
    public static boolean alwaysTrue(Object self, Object arg) {
        return true;
    }

    /** Replacement for Stream.noneMatch(Predicate) over Mojang's profile keys (authlib 4.x/5.x). */
    public static boolean alwaysFalse(Object self, Object arg) {
        return false;
    }

    @SuppressWarnings("unchecked")
    private static <T extends Throwable> T sneakyThrow(Throwable t) throws T {
        throw (T) t;
    }
}
