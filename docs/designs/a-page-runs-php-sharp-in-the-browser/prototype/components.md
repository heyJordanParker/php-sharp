# The components `sharp add component` writes, 59 in all

Each name is a file of shadcn's registry, read on 24 December 2026, with the parts it exports. PHP#'s has the same parts, with the same props under the same names.

The wins were measured on one page with a dialog, with Rust in PHP#'s place: a download of 10 KB, where shadcn's React files take 101 KB, and a dialog that opens in 1 ms, where theirs takes 5 to 6.

What differs:

- `className` is `class`, as HTML and a PHP# view write it.
- A part named `...Portal` or `...Overlay` is gone, because the browser's own `<dialog>` and popover do its work.
- `asChild` is gone. A part that has it draws a link when it is given an `href`, as `<Button href="/help">` and `<SidebarMenuButton href="/orders">`, and a button when it isn't. shadcn-svelte's `Button` does the same. A trigger draws its own button and takes `Button`'s `variant` and `size`.
- An icon is a component of the app, which `sharp add icon` writes, in place of an import from `lucide-react`.
- `form` is gone, because it ties React's form library to the inputs. A PHP# form checks itself, and `field` draws the messages.
- `direction` is gone, because HTML's `dir` does it.

- `accordion`: `Accordion`, `AccordionItem`, `AccordionTrigger`, `AccordionContent`
- `alert-dialog`: `AlertDialog`, `AlertDialogAction`, `AlertDialogCancel`, `AlertDialogContent`, `AlertDialogDescription`, `AlertDialogFooter`, `AlertDialogHeader`, `AlertDialogMedia`, `AlertDialogTitle`, `AlertDialogTrigger`
- `alert`: `Alert`, `AlertTitle`, `AlertDescription`
- `aspect-ratio`: `AspectRatio`
- `attachment`: `Attachment`, `AttachmentGroup`, `AttachmentMedia`, `AttachmentContent`, `AttachmentTitle`, `AttachmentDescription`, `AttachmentActions`, `AttachmentAction`, `AttachmentTrigger`
- `avatar`: `Avatar`, `AvatarImage`, `AvatarFallback`, `AvatarBadge`, `AvatarGroup`, `AvatarGroupCount`
- `badge`: `Badge`
- `breadcrumb`: `Breadcrumb`, `BreadcrumbList`, `BreadcrumbItem`, `BreadcrumbLink`, `BreadcrumbPage`, `BreadcrumbSeparator`, `BreadcrumbEllipsis`
- `bubble`: `BubbleGroup`, `Bubble`, `BubbleContent`, `BubbleReactions`
- `button-group`: `ButtonGroup`, `ButtonGroupSeparator`, `ButtonGroupText`
- `button`: `Button`
- `calendar`: `Calendar`, `CalendarDayButton`
- `card`: `Card`, `CardHeader`, `CardFooter`, `CardTitle`, `CardAction`, `CardDescription`, `CardContent`
- `carousel`: `Carousel`, `CarouselContent`, `CarouselItem`, `CarouselPrevious`, `CarouselNext`
- `chart`: `ChartContainer`, `ChartTooltip`, `ChartTooltipContent`, `ChartLegend`, `ChartLegendContent`, `ChartStyle`
- `checkbox`: `Checkbox`
- `collapsible`: `Collapsible`, `CollapsibleTrigger`, `CollapsibleContent`
- `combobox`: `Combobox`, `ComboboxInput`, `ComboboxContent`, `ComboboxList`, `ComboboxItem`, `ComboboxGroup`, `ComboboxLabel`, `ComboboxCollection`, `ComboboxEmpty`, `ComboboxSeparator`, `ComboboxChips`, `ComboboxChip`, `ComboboxChipsInput`, `ComboboxTrigger`, `ComboboxValue`
- `command`: `Command`, `CommandDialog`, `CommandInput`, `CommandList`, `CommandEmpty`, `CommandGroup`, `CommandItem`, `CommandShortcut`, `CommandSeparator`
- `context-menu`: `ContextMenu`, `ContextMenuTrigger`, `ContextMenuContent`, `ContextMenuItem`, `ContextMenuCheckboxItem`, `ContextMenuRadioItem`, `ContextMenuLabel`, `ContextMenuSeparator`, `ContextMenuShortcut`, `ContextMenuGroup`, `ContextMenuSub`, `ContextMenuSubContent`, `ContextMenuSubTrigger`, `ContextMenuRadioGroup`
- `dialog`: `Dialog`, `DialogClose`, `DialogContent`, `DialogDescription`, `DialogFooter`, `DialogHeader`, `DialogTitle`, `DialogTrigger`
- `drawer`: `Drawer`, `DrawerTrigger`, `DrawerClose`, `DrawerContent`, `DrawerHeader`, `DrawerFooter`, `DrawerTitle`, `DrawerDescription`
- `dropdown-menu`: `DropdownMenu`, `DropdownMenuTrigger`, `DropdownMenuContent`, `DropdownMenuGroup`, `DropdownMenuLabel`, `DropdownMenuItem`, `DropdownMenuCheckboxItem`, `DropdownMenuRadioGroup`, `DropdownMenuRadioItem`, `DropdownMenuSeparator`, `DropdownMenuShortcut`, `DropdownMenuSub`, `DropdownMenuSubTrigger`, `DropdownMenuSubContent`
- `empty`: `Empty`, `EmptyHeader`, `EmptyTitle`, `EmptyDescription`, `EmptyContent`, `EmptyMedia`
- `field`: `Field`, `FieldLabel`, `FieldDescription`, `FieldError`, `FieldGroup`, `FieldLegend`, `FieldSeparator`, `FieldSet`, `FieldContent`, `FieldTitle`
- `hover-card`: `HoverCard`, `HoverCardTrigger`, `HoverCardContent`
- `input-group`: `InputGroup`, `InputGroupAddon`, `InputGroupButton`, `InputGroupText`, `InputGroupInput`, `InputGroupTextarea`
- `input-otp`: `InputOTP`, `InputOTPGroup`, `InputOTPSlot`, `InputOTPSeparator`
- `input`: `Input`
- `item`: `Item`, `ItemMedia`, `ItemContent`, `ItemActions`, `ItemGroup`, `ItemSeparator`, `ItemTitle`, `ItemDescription`, `ItemHeader`, `ItemFooter`
- `kbd`: `Kbd`, `KbdGroup`
- `label`: `Label`
- `marker`: `Marker`, `MarkerIcon`, `MarkerContent`
- `menubar`: `Menubar`, `MenubarMenu`, `MenubarTrigger`, `MenubarContent`, `MenubarGroup`, `MenubarSeparator`, `MenubarLabel`, `MenubarItem`, `MenubarShortcut`, `MenubarCheckboxItem`, `MenubarRadioGroup`, `MenubarRadioItem`, `MenubarSub`, `MenubarSubTrigger`, `MenubarSubContent`
- `message-scroller`: `MessageScrollerProvider`, `MessageScroller`, `MessageScrollerViewport`, `MessageScrollerContent`, `MessageScrollerItem`, `MessageScrollerButton`
- `message`: `MessageGroup`, `Message`, `MessageAvatar`, `MessageContent`, `MessageFooter`, `MessageHeader`
- `native-select`: `NativeSelect`, `NativeSelectOptGroup`, `NativeSelectOption`
- `navigation-menu`: `NavigationMenu`, `NavigationMenuList`, `NavigationMenuItem`, `NavigationMenuContent`, `NavigationMenuTrigger`, `NavigationMenuLink`, `NavigationMenuIndicator`, `NavigationMenuViewport`
- `pagination`: `Pagination`, `PaginationContent`, `PaginationLink`, `PaginationItem`, `PaginationPrevious`, `PaginationNext`, `PaginationEllipsis`
- `popover`: `Popover`, `PopoverTrigger`, `PopoverContent`, `PopoverAnchor`, `PopoverHeader`, `PopoverTitle`, `PopoverDescription`
- `progress`: `Progress`
- `radio-group`: `RadioGroup`, `RadioGroupItem`
- `resizable`: `ResizableHandle`, `ResizablePanel`, `ResizablePanelGroup`
- `scroll-area`: `ScrollArea`, `ScrollBar`
- `select`: `Select`, `SelectContent`, `SelectGroup`, `SelectItem`, `SelectLabel`, `SelectScrollDownButton`, `SelectScrollUpButton`, `SelectSeparator`, `SelectTrigger`, `SelectValue`
- `separator`: `Separator`
- `sheet`: `Sheet`, `SheetTrigger`, `SheetClose`, `SheetContent`, `SheetHeader`, `SheetFooter`, `SheetTitle`, `SheetDescription`
- `sidebar`: `Sidebar`, `SidebarContent`, `SidebarFooter`, `SidebarGroup`, `SidebarGroupAction`, `SidebarGroupContent`, `SidebarGroupLabel`, `SidebarHeader`, `SidebarInput`, `SidebarInset`, `SidebarMenu`, `SidebarMenuAction`, `SidebarMenuBadge`, `SidebarMenuButton`, `SidebarMenuItem`, `SidebarMenuSkeleton`, `SidebarMenuSub`, `SidebarMenuSubButton`, `SidebarMenuSubItem`, `SidebarProvider`, `SidebarRail`, `SidebarSeparator`, `SidebarTrigger`
- `skeleton`: `Skeleton`
- `slider`: `Slider`
- `sonner`: `Toaster`
- `spinner`: `Spinner`
- `switch`: `Switch`
- `table`: `Table`, `TableHeader`, `TableBody`, `TableFooter`, `TableHead`, `TableRow`, `TableCell`, `TableCaption`
- `tabs`: `Tabs`, `TabsList`, `TabsTrigger`, `TabsContent`
- `textarea`: `Textarea`
- `toggle-group`: `ToggleGroup`, `ToggleGroupItem`
- `toggle`: `Toggle`
- `tooltip`: `Tooltip`, `TooltipTrigger`, `TooltipContent`, `TooltipProvider`
