//! Preserve Tauri's ACL, argument extraction and serialization while retaining
//! a desktop admission permit for the lifetime of each asynchronous command.
use heck::ToLowerCamelCase;
use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{
    parenthesized,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    Attribute, Ident, Path, Token,
};

struct Route {
    attributes: Vec<Attribute>,
    path: Path,
    arguments: Option<Punctuated<Ident, Token![,]>>,
}

impl Parse for Route {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let attributes = input.call(Attribute::parse_outer)?;
        let asynchronous = input.parse::<Option<Token![async]>>()?.is_some();
        let path = input.parse::<Path>()?;
        let arguments = if asynchronous {
            let args;
            parenthesized!(args in input);
            Some(args.parse_terminated(Ident::parse, Token![,])?)
        } else {
            None
        };
        Ok(Self {
            attributes,
            path,
            arguments,
        })
    }
}

#[proc_macro]
pub fn handler(input: TokenStream) -> TokenStream {
    let routes =
        syn::parse_macro_input!(input with Punctuated::<Route, Token![,]>::parse_terminated);
    let mut sync = Vec::new();
    let mut names = Vec::new();
    let mut dispatch = Vec::new();
    for Route {
        attributes,
        path,
        arguments,
    } in routes
    {
        let Some(args) = arguments else {
            sync.push(quote!(#(#attributes)* #path));
            continue;
        };
        let mut name = path.clone();
        let ident = &path.segments.last().unwrap().ident;
        name.segments.last_mut().unwrap().ident = format_ident!("__tauri_command_name_{ident}");
        let keys = args.iter().map(|arg| {
            arg.to_string()
                .trim_start_matches("r#")
                .to_lower_camel_case()
        });
        names.push(quote!(#(#attributes)* #name!() => true));
        dispatch.push(quote! {
            // Keep the large desktop match from allocating every command future
            // on one Windows debug stack (the upstream Tauri wrapper does this too).
            #(#attributes)* #name!() => (move || {
                let tauri::ipc::Invoke { message, resolver, acl } = invoke;
                resolver.respond_async_serialized(lease.respond(async move {
                    use tauri::ipc::private::*;
                    let future = #path(#(tauri::ipc::CommandArg::from_command(tauri::ipc::CommandItem {
                        plugin: None, name: #name!(), key: #keys, message: &message, acl: &acl,
                    })?),*);
                    let kind = (&future).async_kind();
                    kind.future(future).await
                }));
                true
            })()
        });
    }
    quote! {
        crate::command_dispatch::route_commands(
            tauri::generate_handler![#(#sync),*],
            |name| match name { #(#names,)* _ => false },
            |invoke, lease| match invoke.message.command() { #(#dispatch,)* _ => false },
        )
    }
    .into()
}
