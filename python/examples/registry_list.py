"""List the service types and services of a GA4GH Service Registry.

Run from ``python/`` after installing the bindings::

    python examples/registry_list.py https://registry.example.org/ga4gh/registry/v1 --type tes
"""

import argparse

from ga4gh_sdk import Configuration, ServiceRegistry


def printable(value: str) -> str:
    """Escapes characters that a terminal could interpret, such as escape sequences.

    The registry controls these values, so they are escaped for display only; the
    services keep the original values for further requests.

    Args:
        value: A value from the registry.

    Returns:
        The value with each non-printable character as a Python escape, such as `\\x1b`.
    """
    return "".join(char if char.isprintable() else repr(char)[1:-1] for char in value)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("api_root", help="Service Registry API root, including /ga4gh/registry/v1")
    parser.add_argument("--type", dest="artifact", help="Only list services of this type artifact, such as tes")
    args = parser.parse_args()

    registry = ServiceRegistry(Configuration(args.api_root))
    types = registry.list_service_types()
    print("Types:", ", ".join(printable(f"{t['group']}:{t['artifact']}:{t['version']}") for t in types))
    for service in registry.list_services(artifact=args.artifact):
        print(printable(service.id), printable(service.artifact), printable(service.url))


if __name__ == "__main__":
    main()
