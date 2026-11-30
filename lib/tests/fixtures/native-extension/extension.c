/* Shared fixture used through the C header by Rust and Python boundary tests. */
#include "ga4gh_extension.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#ifdef _WIN32
#include <windows.h>
#define EXPORT __declspec(dllexport)

static void pause_ms(void) {
    Sleep(2);
}
#else
#include <unistd.h>
#define EXPORT __attribute__((visibility("default")))

static void pause_ms(void) {
    usleep(2000);
}
#endif

#ifndef PLUGIN_NAME
#define PLUGIN_NAME "fixture"
#endif
#ifndef PLUGIN_VERSION
#define PLUGIN_VERSION "1.0.0"
#endif
#ifndef TABLE_ABI
#define TABLE_ABI 1
#endif
#ifndef TABLE_SIZE
#define TABLE_SIZE sizeof(Ga4ghExtensionApiV1)
#endif
#ifndef TARGET_TRIPLE
#error Define TARGET_TRIPLE to the host Rust target triple
#endif

#if defined(OBSERVER_FIXTURE) || defined(OBSERVER_ECHO_FIXTURE)
#define OBSERVER_CAPS ",\"ga4gh.service-info.observer\":[1]"
#else
#define OBSERVER_CAPS ""
#endif
#ifdef CONNECTION_FIXTURE
#define CONNECTION_CAPS ",\"ga4gh.transport.connection\":[1]"
#else
#define CONNECTION_CAPS ""
#endif

static const char descriptor[] =
    "{\"name\":\"" PLUGIN_NAME "\",\"version\":\"" PLUGIN_VERSION
    "\",\"target\":\"" TARGET_TRIPLE "\",\"abi_version\":1,\"capabilities\":{\"test\":[1,2]" OBSERVER_CAPS CONNECTION_CAPS "}}";

typedef struct {
    unsigned char *configuration;
    size_t configuration_len;
    size_t pending_buffers;
#if defined(OBSERVER_FIXTURE) || defined(OBSERVER_ECHO_FIXTURE)
    size_t observer_calls;
#endif
    char drop_path[2048];
} Instance;

static Ga4ghOwnedBytes copy_bytes(const unsigned char *data, size_t len) {
    Ga4ghOwnedBytes output = {NULL, len};
    if (len) {
        output.data = (unsigned char *)malloc(len);
        if (!output.data) {
            abort();
        }
        memcpy(output.data, data, len);
    }
    return output;
}

static int bytes_equal(Ga4ghBytes bytes, const char *text) {
    return bytes.len == strlen(text) &&
        (!bytes.len || memcmp(bytes.data, text, bytes.len) == 0);
}

static void path_string(char *output, size_t capacity, Ga4ghBytes input, const char *suffix) {
    size_t len = input.len;
    if (len + strlen(suffix) >= capacity) {
        abort();
    }
    if (len) {
        memcpy(output, input.data, len);
    }
    strcpy(output + len, suffix);
}

static void touch_file(const char *path, const char *text) {
    FILE *file = fopen(path, "wb");
    if (!file) {
        abort();
    }
    fputs(text, file);
    fclose(file);
}

static int file_exists(const char *path) {
    FILE *file = fopen(path, "rb");
    if (!file) {
        return 0;
    }
    fclose(file);
    return 1;
}

static int wait_for_release(const char *path) {
    time_t deadline = time(NULL) + 15;
    while (!file_exists(path)) {
        if (time(NULL) > deadline) {
            return 0;
        }
        pause_ms();
    }
    return 1;
}

static int32_t create_instance(Ga4ghBytes configuration, void **output, Ga4ghOwnedBytes *error) {
    if (configuration.len >= 4 && memcmp(configuration.data, "fail", 4) == 0) {
        *error = copy_bytes(configuration.data, configuration.len);
        return 7;
    }
    Instance *instance = (Instance *)calloc(1, sizeof(Instance));
    if (!instance) {
        abort();
    }
    Ga4ghOwnedBytes copied = copy_bytes(configuration.data, configuration.len);
    instance->configuration = copied.data;
    instance->configuration_len = copied.len;
    *output = instance;
    return 0;
}

static int32_t invoke(
    void *handle,
    Ga4ghBytes capability,
    uint32_t revision,
    Ga4ghBytes operation,
    Ga4ghBytes input,
    Ga4ghOwnedBytes *output
) {
    Instance *instance = (Instance *)handle;
    int32_t status = 0;
#ifdef CONNECTION_FIXTURE
    if (bytes_equal(capability, "ga4gh.transport.connection") && revision == 1) {
        const char *path;
        if (bytes_equal(operation, "prepare")) {
            path = CONNECTION_PREFIX ".plan";
        } else if (bytes_equal(operation, "complete")) {
            touch_file(CONNECTION_PREFIX ".entered", "entered");
            if (!wait_for_release(CONNECTION_PREFIX ".release")) {
                return 10;
            }
            path = CONNECTION_PREFIX ".decision";
        } else {
            return 9;
        }
        FILE *file = fopen(path, "rb");
        if (!file || fseek(file, 0, SEEK_END)) {
            abort();
        }
        long length = ftell(file);
        if (length < 0 || length > 1024 * 1024 || fseek(file, 0, SEEK_SET)) {
            abort();
        }
        output->data = malloc((size_t)length);
        output->len = (size_t)length;
        if (!output->data || fread(output->data, 1, output->len, file) != output->len) {
            abort();
        }
        fclose(file);
        instance->pending_buffers++;
        if (bytes_equal(operation, "complete")) {
            touch_file(CONNECTION_PREFIX ".finished", "finished");
        }
        return 0;
    }
#endif
#ifdef OBSERVER_ECHO_FIXTURE
    if (bytes_equal(capability, "ga4gh.service-info.observer") && revision == 1 &&
        bytes_equal(operation, "on_response")) {
        instance->observer_calls++;
        Ga4ghBytes config = {instance->configuration, instance->configuration_len};
        if (bytes_equal(config, "empty-error")) {
            return 3;
        }
        static const char before[] = "{\"result\":";
        static const char middle[] = ",\"artifacts\":[{\"name\":\"raw\",\"media_type\":\"application/json\",\"content\":\"";
        static const char after[] = "\"}]}";
        static const char hex[] = "0123456789abcdef";
        if (input.len > (SIZE_MAX - sizeof(before) - sizeof(middle) - sizeof(after)) / 7) {
            abort();
        }
        unsigned char *buffer = malloc(sizeof(before) + sizeof(middle) + 7 * input.len + sizeof(after));
        if (!buffer) {
            abort();
        }
        size_t length = sizeof(before) - 1;
        memcpy(buffer, before, length);
        memcpy(buffer + length, input.data, input.len);
        length += input.len;
        memcpy(buffer + length, middle, sizeof(middle) - 1);
        length += sizeof(middle) - 1;
        for (size_t n = 0; n < input.len; n++) {
            unsigned char c = input.data[n];
            if (c == '"' || c == '\\') {
                buffer[length++] = '\\';
                buffer[length++] = c;
            } else if (c < 0x20) {
                memcpy(buffer + length, "\\u00", 4);
                length += 4;
                buffer[length++] = hex[c >> 4];
                buffer[length++] = hex[c & 15];
            } else {
                buffer[length++] = c;
            }
        }
        memcpy(buffer + length, after, sizeof(after) - 1);
        length += sizeof(after) - 1;
        output->data = buffer;
        output->len = length;
        instance->pending_buffers++;
        return 0;
    }
#endif
#ifdef OBSERVER_FIXTURE
    if (bytes_equal(capability, "ga4gh.service-info.observer") && revision == 1 &&
        bytes_equal(operation, "on_response")) {
        char suffix[64];
        char entered[2048];
        char release[2048];
        Ga4ghBytes prefix = {instance->configuration, instance->configuration_len};
        instance->observer_calls++;
        snprintf(suffix, sizeof(suffix), ".%zu.entered", instance->observer_calls);
        path_string(entered, sizeof(entered), prefix, suffix);
        snprintf(suffix, sizeof(suffix), ".%zu.release", instance->observer_calls);
        path_string(release, sizeof(release), prefix, suffix);
        touch_file(entered, "entered");
        if (!wait_for_release(release)) {
            return 10;
        }
        static const char reply[] = "{\"result\":{\"observed\":true},\"artifacts\":[{\"name\":\"reply\",\"media_type\":\"text/plain\",\"content\":\"native reply\"}]}";
        *output = copy_bytes((const unsigned char *)reply, sizeof(reply) - 1);
        instance->pending_buffers++;
        return 0;
    }
#endif
    if (!bytes_equal(capability, "test") || (revision != 1 && revision != 2)) {
        return 9;
    }
#if defined(OBSERVER_FIXTURE) || defined(OBSERVER_ECHO_FIXTURE)
    if (bytes_equal(operation, "observer_calls")) {
        char count[32];
        int length = snprintf(count, sizeof(count), "%zu", instance->observer_calls);
        *output = copy_bytes((const unsigned char *)count, (size_t)length);
        instance->pending_buffers++;
        return 0;
    }
#endif
    if (bytes_equal(operation, "configuration")) {
        *output = copy_bytes(instance->configuration, instance->configuration_len);
    } else if (bytes_equal(operation, "set_drop_path")) {
        path_string(instance->drop_path, sizeof(instance->drop_path), input, "");
    } else if (bytes_equal(operation, "wait")) {
        char entered[2048];
        char release[2048];
        path_string(entered, sizeof(entered), input, ".entered");
        path_string(release, sizeof(release), input, ".release");
        touch_file(entered, "entered");
        if (!wait_for_release(release)) {
            return 10;
        }
        *output = copy_bytes(input.data, input.len);
    } else if (bytes_equal(operation, "touch")) {
        char path[2048];
        path_string(path, sizeof(path), input, "");
        touch_file(path, "touched");
    } else {
        *output = copy_bytes(input.data, input.len);
        if (bytes_equal(operation, "fail")) {
            status = 8;
        } else if (bytes_equal(operation, "technical_failure")) {
            /* Exercise the Verifier's technical-failure status in both hosts. */
            status = 3;
        }
    }
    if (output->data) {
        instance->pending_buffers++;
    }
    return status;
}

static void destroy_instance(void *handle) {
    Instance *instance = (Instance *)handle;
    if (instance->drop_path[0]) {
        const char *state = instance->pending_buffers ? "unreleased" : "destroyed";
        touch_file(instance->drop_path, state);
    }
    free(instance->configuration);
    free(instance);
}

static void free_buffer(void *handle, Ga4ghOwnedBytes buffer) {
    if (handle && buffer.data) {
        ((Instance *)handle)->pending_buffers--;
    }
    free(buffer.data);
}

/* Extra bytes exercise compatible extension of the API table. */
static const struct {
    Ga4ghExtensionApiV1 api;
    uint64_t future_field;
} table = {
    {
        {TABLE_ABI, TABLE_SIZE},
        {(const uint8_t *)descriptor, sizeof(descriptor) - 1},
        create_instance,
        invoke,
        destroy_instance,
        free_buffer
    },
    42
};

EXPORT const Ga4ghExtensionApiV1 *ga4gh_extension_get_api_v1(void) {
#ifdef ENTRY_WAIT_PREFIX
    touch_file(ENTRY_WAIT_PREFIX ".entered", "entered");
    if (!wait_for_release(ENTRY_WAIT_PREFIX ".release")) {
        abort();
    }
#endif
    return &table.api;
}
